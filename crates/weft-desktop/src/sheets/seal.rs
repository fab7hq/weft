//! A Seal's Details: what it decided, the Eval it seals, and its receipt as
//! RingFrame checked it through the daemon.

use std::path::Path;

use weft_core::offers::{SealDetail, SealedEval};
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::SheetAct;
use crate::daemon::{ProjectClient, Then};
use crate::gpui::{Element, div, palette};
use crate::ui::{
    Size, Tone, button, close_button, note, section_label, sheet, sheet_body, sheet_foot,
    sheet_head,
};

/// A Seal's page: its Eval, its receipt and the Asks it closed.
pub(super) fn render(props: &SheetProps, project: &Path, seal_id: &str) -> Element {
    let detail = props.client(project).and_then(|c| {
        let seal = c.work.record.seals.iter().find(|s| s.id == seal_id)?;
        let checked = c.read.get(&Then::Seal { seal: seal_id.to_string() });
        Some(weft_core::offers::seal_detail(seal, &c.units, &c.work.record, checked))
    });
    let Some(d) = detail else {
        return sheet(
            "sheet SealDetail",
            sheet_head(seal_id, None),
            sheet_body().child(note(word("desktop.seal.gone"), palette::MUTED)),
            sheet_foot(Vec::new(), vec![close_button()]),
        );
    };

    let opens = |ev: &SealedEval| SheetAct::EvalView {
        project: project.to_path_buf(),
        eval: ev.eval.clone(),
    };
    let sealed = d.eval.as_ref().map(|ev| {
        let mut said = fill("desktop.seal.seals", &[("n", &ev.n.to_string())]);
        if let Some(r) = ev.report {
            said.push_str(&format!(" · {}", r.plain()));
        }
        div()
            .on_click(opens(ev))
            .font_size(13)
            .color(palette::BLUE_BORDER)
            .text(format!("{said} ›"))
    });
    let mut body = sheet_body()
        .children(sealed)
        .child(div().font_mono().font_size(12).color(palette::DIM).text(format!(
            "{}: {}",
            word("web.seal.receipt"),
            d.receipt
        )))
        .children(receipt_holds(props, project, &d));
    if !d.asks.is_empty() {
        body = body
            .child(section_label(word("web.seal.asks")))
            .child(super::eval::ask_rows(project, &d.asks));
    }
    body = body.child(note(word("web.seal.final"), palette::MUTED));

    let view = d.eval.as_ref().map(|ev| {
        button("btn Eval view", word("act.eval_view"), opens(ev), Tone::Plain, Size::Sheet)
    });
    sheet(
        "sheet SealDetail",
        sheet_head(
            fill("tree.seal", &[("n", &d.n.to_string())]),
            Some((d.decision, palette::TEAL)),
        ),
        body,
        sheet_foot(view.into_iter().collect(), vec![close_button()]),
    )
}

/// Whether the receipt still holds is RingFrame's to say; until it has,
/// nothing is claimed.
fn receipt_holds(props: &SheetProps, project: &Path, d: &SealDetail) -> Vec<Element> {
    match d.holds {
        Some(true) => vec![note(word("web.seal.holds"), palette::TEAL)],
        Some(false) => {
            let broken = d.broken.iter().map(|b| note(format!("✗ {b}"), palette::RED));
            std::iter::once(note(word("web.seal.broken"), palette::RED)).chain(broken).collect()
        }
        None => vec![receipt_unchecked(props, project, &d.seal)],
    }
}

/// Checked each time it opens: said while RingFrame checks, and why when it
/// could not.
fn receipt_unchecked(props: &SheetProps, project: &Path, seal: &str) -> Element {
    let then = Then::Seal { seal: seal.to_string() };
    let c = props.client(project);
    if let Some(c) = c.filter(|c| c.owes(&then)) {
        return receipt_checking(c, seal);
    }
    match c.and_then(|c| c.refused.get(&then)) {
        Some(why) => crate::waiting::failed(
            fill("wait.could_not_check_receipt", &[("why", why)]),
            Some(SheetAct::TryAgain { project: project.to_path_buf(), then }.into()),
        ),
        None => note(word("desktop.seal.unchecked"), palette::MUTED),
    }
}

/// RingFrame checks the receipt: how many files it has read of how many, as it
/// says.
fn receipt_checking(c: &ProjectClient, seal: &str) -> Element {
    let line = crate::waiting::busy_line(word("wait.checking_receipt"), palette::MUTED)
        .layer("receipt checking");
    let job = c.job(|j| j.kind == "seal_check" && j.on.seal.as_deref() == Some(seal));
    let counted = job.and_then(|p| Some((crate::waiting::count(p.now_step()?)?, p.job.share)));
    let Some((count, share)) = counted else { return line };
    line.child(
        div().layer("step count").font_mono().font_size(12).color(palette::MUTED).text(count),
    )
    .children(share.map(|s| {
        crate::waiting::share_bar(Some(s))
            .layer("receipt progress")
            .w(120)
            .style("align-self", "center")
    }))
}
