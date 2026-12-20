//! A unit of work's Details: its workflow in order, each step opening its
//! own Details, and the unit's acts.

use std::path::Path;

use weft_core::offers::Step;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{SheetAct, TreeAct};
use crate::gpui::{Element, div, palette};
use crate::tree_view::status_colour;
use crate::ui::{
    close_button, note, row_list, section_label, sheet, sheet_body, sheet_foot, sheet_head,
};

pub(super) fn render(props: &SheetProps, project: &Path, unit: &str) -> Element {
    let client = props.client(project);
    let row = props.listed(project).and_then(|l| l.work_row(unit));
    let detail = client.and_then(|c| {
        let u = c.work.of_ask(unit)?;
        let judges =
            |e: &str| c.records.get(e).and_then(|v| serde_json::from_value(v.clone()).ok());
        let why = row.map_or((None, None), |r| (r.eval.clone(), r.seal.clone()));
        Some(weft_core::offers::unit_detail(u, &c.units, &c.work.record, &judges, why, c.zone))
    });
    let Some(d) = detail else {
        return sheet(
            "sheet Unit",
            sheet_head(unit, None),
            sheet_body().child(note(word("desktop.work.gone"), palette::MUTED)),
            sheet_foot(Vec::new(), vec![close_button()]),
        );
    };
    let colour = status_colour(&d.status);
    let head = div()
        .self_stretch()
        .flex_col()
        .gap(4)
        .style("padding", "16px 20px 12px 20px")
        .border_bottom(palette::LINE)
        .child(
            div()
                .flex_row()
                .gap(10)
                .items_baseline()
                .child(div().flex_1().font_weight(600).font_size(18).text(d.title.clone()))
                .child(
                    div()
                        .font_mono()
                        .font_size(12)
                        .color(colour)
                        .text(weft_core::tree::status_word(&d.status)),
                ),
        )
        .child(div().font_size(12).color(palette::MUTED).text(d.aside.clone()));

    let at = project.to_path_buf();
    let mut n = 0;
    let steps: Vec<Element> = d
        .steps
        .iter()
        .map(|s| {
            n += 1;
            // The whole row opens its stage; the right side says so, or is the Eval view's link.
            type Row = (String, Element, Option<String>, Option<TreeAct>, Option<Element>);
            let (label, text, aside, opens, right): Row = match s {
                Step::Ask { unit, title, follow_up, aside } => (
                    word(if *follow_up { "act.follow_up" } else { "act.ask" }).into(),
                    div().font_size(14).text(title.clone()),
                    Some(aside.clone()),
                    Some(TreeAct::SelectAsk { project: at.clone(), unit: unit.clone() }),
                    Some(chevron()),
                ),
                Step::Eval { eval, n, report, aside } => {
                    let said = match report {
                        Some(r) => div().font_size(14).color(report_colour(r)).text(r.plain()),
                        None => {
                            div().font_size(14).color(palette::AMBER).text(word("tree.judging"))
                        }
                    };
                    (
                        fill("tree.eval", &[("n", &n.to_string())]),
                        said,
                        Some(aside.clone()),
                        Some(TreeAct::SelectEval { project: at.clone(), eval: eval.clone() }),
                        Some(
                            div()
                                .on_click(SheetAct::EvalView {
                                    project: at.clone(),
                                    eval: eval.clone(),
                                })
                                .shrink_0()
                                .font_size(13)
                                .color(palette::BLUE_BORDER)
                                .text(format!("{} ›", word("act.eval_view"))),
                        ),
                    )
                }
                Step::Seal { seal, decision, reason, aside, .. } => (
                    word("act.seal").into(),
                    div().font_size(14).text(match reason {
                        Some(r) => format!("{decision} · {r}"),
                        None => decision.clone(),
                    }),
                    Some(aside.clone()),
                    Some(TreeAct::SelectSeal { project: at.clone(), seal: seal.clone() }),
                    Some(chevron()),
                ),
                Step::NotSealed => (
                    word("act.seal").into(),
                    div().font_size(14).color(palette::DIM).text(word("unit.not_sealed")),
                    None,
                    None,
                    None,
                ),
            };
            let mut col = div()
                .flex_1()
                .style("min-width", "0")
                .flex_col()
                .gap(3)
                .child(section_label(label))
                .child(text);
            if let Some(a) = aside {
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
            if let Some(act) = opens {
                step = step.on_click(act);
            }
            if let Some(right) = right {
                step = step.child(right);
            }
            step
        })
        .collect();
    let body = sheet_body()
        .gap(4)
        .style("padding", "12px 20px")
        .child(section_label(word("unit.workflow")))
        .child(row_list(steps));

    sheet("sheet Unit", head, body, sheet_foot(Vec::new(), vec![close_button()]))
}

fn chevron() -> Element {
    div().shrink_0().font_size(12).color(palette::DIM).text("›")
}

fn report_colour(r: &weft_core::ledger::Report) -> &'static str {
    crate::ui::report_colour(r)
}
