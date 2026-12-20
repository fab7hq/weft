//! One piece of a team's work: who it was given to, each once with its
//! tries, how its Eval and the person's decision stand, and what they may do.

use std::path::Path;

use weft_core::eval_page::head;
use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::{colour, model, now};
use crate::action::{SheetAct, TeamAct, TreeAct};
use crate::gpui::{Element, div, palette, span};
use crate::team::{Given, unit_of};
use crate::ui::{Size, Tone, button, page_head, row_list, section_label, sheet_body, sheet_foot};

pub(super) fn render(props: &SheetProps, project: &Path, weave: &str, item: &str) -> Element {
    let page = div().layer("sheet TeamWork").flex_1().self_stretch().flex_col();
    let found = model(props, project, weave)
        .and_then(|t| Some((t.work.iter().find(|w| w.item == item)?.clone(), t)));
    let (Some((w, team)), Some(client)) = (found, props.client(project)) else {
        // Decided, so it is no longer the team's: its Evals are in History.
        return page.child(sheet_body().child(div().color(palette::MUTED).text(word("team.done"))));
    };
    let record = &client.work.record;
    let held = team.standing == crate::team::Standing::Held;
    let eval = record.eval_of(&unit_of(item));
    let stands = eval.map(|e| head(e, record, ("", None), None, (now(), client.zone)));

    let fact = |name: &str, said: String, ink: &'static str| {
        div()
            .layer(format!("fact {name}"))
            .flex_row()
            .items_baseline()
            .gap(8)
            .font_size(12)
            .child(span(word(name)).font_mono().font_size(10).font_weight(600).color(palette::DIM))
            .child(span(said).color(ink))
    };
    let none = || word("eval.no_seal").to_string();
    let (read, ink) = match &stands {
        Some(h) if h.reading => (format!("● {}", h.eval), palette::TEAL),
        Some(h) => (format!("{} ›", h.eval), palette::BLUE_BORDER),
        None => (none(), palette::TEXT),
    };
    let mut of_eval = fact("eval.eval", read, ink);
    if let Some(e) = eval {
        let opens = TreeAct::SelectEval { project: project.to_path_buf(), eval: e.id.clone() };
        of_eval = of_eval.role("button").on_click(opens);
    }
    let sealed = stands.as_ref().map_or_else(none, |h| h.seal.clone());
    let facts = div()
        .layer("work facts")
        .flex_row()
        .gap(28)
        .child(fact("team.team_label", w.steps_done(), palette::TEXT))
        .child(of_eval)
        .child(fact("eval.seal", sealed, palette::TEXT));

    let steps = w.given.iter().enumerate().map(|(i, g)| step(project, i + 1, g)).collect();
    let body = sheet_body()
        .gap(14)
        .style("padding", "12px 20px")
        .child(section_label(word("team.steps_label")))
        .child(row_list(steps));

    // A held team goes on first; its agents done, the work may be read, and
    // decided on once it was.
    let reading = stands.as_ref().is_some_and(|h| h.reading);
    let mut acts = Vec::new();
    if held {
        let resume = TeamAct::Resume;
        acts.push(button("btn Resume", word("team.resume"), resume, Tone::Primary, Size::Sheet));
    } else if w.over && !reading {
        if let Some((e, _)) = eval.zip(stands.as_ref().filter(|h| h.may_seal)) {
            let seal = SheetAct::Seal { project: project.to_path_buf(), eval: e.id.clone() };
            acts.push(button("btn Seal", word("act.seal"), seal, Tone::Plain, Size::Sheet));
        }
        let act = TeamAct::Eval(item.to_string());
        acts.push(button("btn Eval", word("act.eval"), act, Tone::Primary, Size::Sheet));
    }
    let of = fill("team.work_of", &[("team", &team.title), ("at", &w.since)]);
    let status = if w.held { format!("■ {}", word("team.held")) } else { w.status.clone() };
    let head = page_head(w.title.clone(), (status, colour(w.tone)), of).child(facts);
    let page = page.child(head).child(body);
    match acts.is_empty() {
        true => page,
        false => page.child(sheet_foot(Vec::new(), acts)),
    }
}

/// An agent's part of it: opened, its pane, or the session it had.
fn step(project: &Path, n: usize, g: &Given) -> Element {
    let aside = |a: &String| div().font_size(12).color(palette::MUTED).text(a.clone());
    let said = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(3)
        .child(section_label(g.agent.clone()))
        .child(div().font_size(14).color(colour(g.tone)).text(g.text.clone()))
        .child(div().flex_col().children(g.asides.iter().map(aside)));
    let n =
        div().w(18).shrink_0().font_mono().font_size(12).color(palette::DIM).text(format!("{n}"));
    let row = div()
        .layer(format!("step {}", g.agent))
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(12, 16)
        .items_start()
        .child(n)
        .child(said);
    let project = project.to_path_buf();
    let opens = match (g.pane, &g.session) {
        (Some(pane), _) => row.on_click(TeamAct::OpenPane { project, pane }),
        (_, Some(session)) => {
            row.on_click(TreeAct::SelectAgent { project, session: session.clone(), pane: None })
        }
        _ => return row,
    };
    opens.child(div().shrink_0().font_size(12).color(palette::BLUE_BORDER).text("›"))
}
