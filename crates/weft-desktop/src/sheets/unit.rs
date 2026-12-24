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

    let at = project.to_path_buf();
    let mut n = 0;
    let steps: Vec<Element> = d
        .steps
        .iter()
        .map(|s| {
            n += 1;
            // The whole row opens its stage; the right side says so, or is the Eval view's link.
            type Row = (String, Element, Option<String>, Option<Action>, Option<Element>);
            let (label, text, aside, opens, right): Row = match s {
                Step::Ask { unit, title, follow_up, aside } => (
                    word(if *follow_up { "act.follow_up" } else { "act.ask" }).into(),
                    div().font_size(14).text(title.clone()),
                    Some(aside.clone()),
                    Some(TreeAct::SelectAsk { project: at.clone(), unit: unit.clone() }.into()),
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
                        Some(SheetAct::EvalView { project: at.clone(), eval: eval.clone() }.into()),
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
                    Some(TreeAct::SelectSeal { project: at.clone(), seal: seal.clone() }.into()),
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
        .gap(14)
        .style("padding", "12px 20px")
        .child(note(format!("■ {}", word("unit.earlier")), palette::AMBER))
        .child(row_list(steps));

    sheet("sheet Unit", head, body, div())
}

fn chevron() -> Element {
    div().shrink_0().font_size(12).color(palette::DIM).text("›")
}

fn report_colour(r: &weft_core::ledger::Report) -> &'static str {
    crate::ui::report_colour(r)
}
