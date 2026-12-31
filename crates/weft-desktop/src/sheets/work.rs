//! A work's Details: where it stands, its session, what was asked and the
//! prompt composed from it, as RingFrame recorded them.

use std::path::Path;

use weft_core::offers::Crumb;
use weft_core::tree::Word;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{SheetAct, TreeAct};
use crate::daemon::{ProjectClient, Then};
use crate::gpui::{Element, div, palette};
use crate::ui::{close_button, note, sheet, sheet_body, sheet_foot, sheet_head};

/// A text read for an Ask through the daemon, once it has been.
fn read_text(props: &SheetProps, project: &Path, then: Then) -> Option<String> {
    let v = props.client(project)?.read.get(&then)?;
    Some(v["text"].as_str()?.trim().to_string()).filter(|t| !t.is_empty())
}

fn boxed(text: String, size: u32, colour: &str) -> Element {
    div()
        .self_stretch()
        .pad(12, 14)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .font_size(size)
        .color(colour)
        .text(text)
}

fn link(text: String, action: impl Into<crate::action::Action>, colour: &str) -> Element {
    div().on_click(action).font_size(12).color(colour).text(text)
}

fn dim(t: &str) -> Element {
    div().font_size(12).color(palette::DIM).text(t)
}

/// The page of one Ask: where it stands, its session, and its words.
pub(super) fn render(props: &SheetProps, project: &Path, unit_id: &str) -> Element {
    let client = props.client(project);
    let Some((c, unit)) =
        client.and_then(|c| Some((c, c.units.iter().find(|u| u.ask_id == unit_id)?)))
    else {
        return sheet(
            "sheet WorkDetail",
            sheet_head(unit_id, None),
            sheet_body().child(note(word("desktop.work.gone"), palette::MUTED)),
            sheet_foot(Vec::new(), vec![close_button()]),
        );
    };
    let source = read_text(props, project, Then::Source { unit: unit_id.to_string() });
    let prompt = read_text(props, project, Then::Wording { unit: unit_id.to_string() });
    let agent = unit.session_ref.as_deref().and_then(|sid| {
        props.listed(project).and_then(|l| l.project.agents.rows.iter().find(|a| a.session == sid))
    });
    let d = weft_core::offers::work_detail(
        unit,
        &c.work.record,
        agent.cloned(),
        source.as_deref(),
        prompt.as_deref(),
        c.zone,
    );

    let mut body = sheet_body().child(stands(project, unit_id, &d.crumb));
    if !d.ask.aside.is_empty() {
        body = body.child(note(format!("{} · {}", d.ask.state, d.ask.aside), palette::MUTED));
    }
    let session = match (&d.session, unit.session_ref.as_deref()) {
        (Some(s), _) => Some((s.harness.clone(), s.session.clone())),
        (None, Some(sid)) => Some((unit.harness.clone(), sid.to_string())),
        (None, None) => None,
    };
    let typed = source
        .map(|text| boxed(text, 14, palette::TEXT))
        .or_else(|| pending(c, Then::Source { unit: unit_id.to_string() }));
    let composed = prompt
        .map(|text| boxed(text, 13, palette::MUTED))
        .or_else(|| pending(c, Then::Wording { unit: unit_id.to_string() }));
    let part = |name: &str, el: Option<Element>| el.map(|el| [dim(name), el]);
    let body = body
        .child(dim(word("web.detail.its_session")))
        .child(session_link(project, session))
        .children(part(word("web.detail.as_typed"), typed).into_iter().flatten())
        .children(
            part(&fill("desktop.work.composed", &[("harness", &unit.harness)]), composed)
                .into_iter()
                .flatten(),
        );

    sheet(
        "sheet WorkDetail",
        sheet_head(d.title, Some((Word::of(unit).say().to_string(), palette::MUTED))),
        body,
        sheet_foot(Vec::new(), vec![close_button()]),
    )
}

/// Where it stands: `› Eval N verdict › Seal M`, or `› not evaluated yet`.
fn stands(project: &Path, unit_id: &str, at: &Crumb) -> Element {
    let crumb = div()
        .self_stretch()
        .flex_row()
        .gap(8)
        .items_center()
        .pad(8, 12)
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .child(dim(unit_id))
        .child(dim("›"));
    match &at.eval {
        Some(ev) => {
            let said = ev.report.map_or_else(|| word("tree.judging").to_string(), |r| r.plain());
            crumb
                .child(link(
                    format!("{} · {said}", fill("tree.eval", &[("n", &ev.n.to_string())])),
                    SheetAct::EvalView { project: project.to_path_buf(), eval: ev.eval.clone() },
                    palette::BLUE_BORDER,
                ))
                .child(dim("›"))
                .child(match &at.seal {
                    Some(sl) => link(
                        fill("tree.seal", &[("n", &sl.n.to_string())]),
                        TreeAct::SelectSeal {
                            project: project.to_path_buf(),
                            seal: sl.seal.clone(),
                        },
                        palette::TEAL,
                    ),
                    None => div().font_size(12).color(palette::MUTED).text(word("tree.not_sealed")),
                })
        }
        None => crumb.child(
            div().font_size(12).color(palette::MUTED).text(word("web.detail.not_evaluated")),
        ),
    }
}

/// The session it was asked in, which a click opens.
fn session_link(project: &Path, session: Option<(String, String)>) -> Element {
    match session {
        Some((harness, sid)) => div()
            .on_click(crate::action::SheetAct::OpenAgent(Box::new(
                TreeAct::SelectAgent {
                    project: project.to_path_buf(),
                    session: sid.clone(),
                    pane: None,
                }
                .into(),
            )))
            .font_size(14)
            .color(palette::BLUE_BORDER)
            .text(format!("{harness} · {sid} ›")),
        None => div().font_size(14).color(palette::MUTED).text(word("desktop.work.no_session")),
    }
}

/// A read that has not come: lines that breathe while it comes, or why it
/// could not be read.
fn pending(c: &ProjectClient, then: Then) -> Option<Element> {
    if c.owes(&then) {
        return Some(crate::waiting::loading(&[480, 560, 320]));
    }
    let why = c.refused.get(&then)?;
    let again = SheetAct::TryAgain { project: c.root.clone(), then };
    Some(crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into())))
}
