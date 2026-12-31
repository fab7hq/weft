//! An Eval an earlier Weft made, read only: its work in order, each step
//! opening its own Details.

use std::path::Path;

use weft_core::offers::Step;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Action, SheetAct, TreeAct};
use crate::gpui::{Element, div, palette};
use crate::tree_view::status_colour;
use crate::ui::{note, page_head, row_list, section_label, sheet, sheet_body, sheet_head};

/// The page of one piece of work: how it stands, and its steps in order.
pub(super) fn render(props: &SheetProps, project: &Path, unit: &str) -> Element {
    let client = props.client(project);
    let detail = client.and_then(|c| {
        let u = c.work.of_ask(unit)?;
        let judges =
            |e: &str| c.records.get(e).and_then(|v| serde_json::from_value(v.clone()).ok());
        let now = crate::tree_view::now_millis();
        let (units, record) = (&c.units, &c.work.record);
        Some(weft_core::offers::unit_detail(u, units, record, &judges, (now, c.zone)))
    });
    let Some(d) = detail else {
        return sheet(
            "sheet Unit",
            sheet_head(unit, None),
            sheet_body().child(note(word("desktop.work.gone"), palette::MUTED)),
            div(),
        );
    };
    let stands = weft_core::tree::status_word(&d.status);
    let head = page_head(d.title.clone(), (stands, status_colour(&d.status)), d.aside.clone());

    let steps = d.steps.iter().enumerate();
    let steps: Vec<Element> = steps.map(|(i, s)| step_row(i + 1, Row::of(project, s))).collect();
    let body = sheet_body()
        .gap(14)
        .style("padding", "12px 20px")
        .child(note(format!("■ {}", word("unit.earlier")), palette::AMBER))
        .child(row_list(steps));

    sheet("sheet Unit", head, body, div())
}

/// What a step's row says, and where it leads.
struct Row {
    label: String,
    text: Element,
    aside: Option<String>,
    /// The whole row opens its stage.
    opens: Option<Action>,
    /// The right side says so, or is the Eval view's link.
    right: Option<Element>,
}

impl Row {
    fn of(project: &Path, step: &Step) -> Row {
        let at = project.to_path_buf();
        match step {
            Step::Ask { unit, title, follow_up, aside } => Row {
                label: word(if *follow_up { "act.follow_up" } else { "act.ask" }).into(),
                text: div().font_size(14).text(title.clone()),
                aside: Some(aside.clone()),
                opens: Some(TreeAct::SelectAsk { project: at, unit: unit.clone() }.into()),
                right: Some(chevron()),
            },
            Step::Eval { eval, n, report, aside } => {
                let view = SheetAct::EvalView { project: at, eval: eval.clone() };
                Row {
                    label: fill("tree.eval", &[("n", &n.to_string())]),
                    text: match report {
                        Some(r) => div().font_size(14).color(report_colour(r)).text(r.plain()),
                        None => {
                            div().font_size(14).color(palette::AMBER).text(word("tree.judging"))
                        }
                    },
                    aside: Some(aside.clone()),
                    opens: Some(view.clone().into()),
                    right: Some(
                        div()
                            .on_click(view)
                            .shrink_0()
                            .font_size(13)
                            .color(palette::BLUE_BORDER)
                            .text(format!("{} ›", word("act.eval_view"))),
                    ),
                }
            }
            Step::Seal { seal, decision, reason, aside, .. } => Row {
                label: word("act.seal").into(),
                text: div().font_size(14).text(match reason {
                    Some(r) => format!("{decision} · {r}"),
                    None => decision.clone(),
                }),
                aside: Some(aside.clone()),
                opens: Some(TreeAct::SelectSeal { project: at, seal: seal.clone() }.into()),
                right: Some(chevron()),
            },
            Step::NotSealed => Row {
                label: word("act.seal").into(),
                text: div().font_size(14).color(palette::DIM).text(word("unit.not_sealed")),
                aside: None,
                opens: None,
                right: None,
            },
        }
    }
}

/// The `n`th step.
fn step_row(n: usize, row: Row) -> Element {
    let mut col = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(3)
        .child(section_label(row.label))
        .child(row.text);
    if let Some(a) = row.aside {
        col = col.child(div().font_size(12).color(palette::MUTED).text(a));
    }
    let mut step = div()
        .layer(format!("step {n}"))
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(12, 16)
        .items_start()
        .child(
            div()
                .w(18)
                .shrink_0()
                .font_mono()
                .font_size(12)
                .color(palette::DIM)
                .text(n.to_string()),
        )
        .child(col);
    if let Some(act) = row.opens {
        step = step.on_click(act);
    }
    if let Some(right) = row.right {
        step = step.child(right);
    }
    step
}

fn chevron() -> Element {
    div().shrink_0().font_size(12).color(palette::DIM).text("›")
}

fn report_colour(r: &weft_core::ledger::Report) -> &'static str {
    crate::ui::report_colour(r)
}
