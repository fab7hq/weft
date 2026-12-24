//! One piece of a team's work: what came of it, who it was given to, each
//! once with its tries, and how its Eval and the person's decision stand.

use std::path::Path;

use weft_core::eval_page::ItemEval;
use weft_core::sessions::day_time;
use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::{colour, model, now, toned};
use crate::action::{SheetAct, TeamAct, TreeAct};
use crate::gpui::{Element, div, palette, span};
use crate::team::{Given, Said, Standing, Tone as Ink, Work, found_tone};
use crate::ui::{
    Size, Tone, button, row_list, section_label, sheet_body, sheet_foot, team_page_head,
};

pub(super) fn render(props: &SheetProps, project: &Path, weave: &str, item: &str) -> Element {
    let page = div().layer("sheet TeamWork").flex_1().self_stretch().flex_col();
    let found = model(props, project, weave)
        .and_then(|t| Some((t.work.iter().find(|w| w.item == item)?.clone(), t)));
    let (Some((w, team)), Some(client)) = (found, props.client(project)) else { return page };
    let of = fill("team.work_of", &[("team", &team.title), ("at", &w.when)]);
    let status = if w.held { format!("■ {}", word("team.held")) } else { w.status.clone() };
    let close = SheetAct::Back;
    let head = team_page_head(w.title.clone(), (status, colour(w.tone)), of, close);

    let mut body = sheet_body().gap(14).style("padding", "12px 20px");
    let at = |ms: i64| day_time(ms, now(), client.zone);
    let earlier = w.read.before.iter().map(|e| earlier(project, e, at(e.at)));
    let results: Vec<Element> = w.said.iter().map(result).chain(earlier).collect();
    if !results.is_empty() {
        let label = if w.over && !w.done { "team.why_not_done" } else { "team.result_label" };
        body = body.child(section_label(word(label))).child(row_list(results));
    }
    if !w.given.is_empty() {
        let steps = w.given.iter().enumerate().map(|(i, g)| step(project, i + 1, g)).collect();
        body = body.child(section_label(word("team.steps_label"))).child(row_list(steps));
    }
    let opening = client.opens_eval(Some(&weft_core::eval_page::unit_of(&w.item)));
    let page = match opening && w.read.now.is_none() {
        true => page.child(head.child(opening_fact(&w))).child(body),
        false => page.child(head.child(facts(project, &w))).child(body),
    };
    match act(&w, team.standing, opening) {
        Some(act) => page.child(sheet_foot(Vec::new(), vec![act])),
        None => page,
    }
}

/// What the person may do: a stopped work, or a held team, goes on first; what it made of the
/// work may be read, until they decided on it.
fn act(w: &Work, standing: Standing, opening: bool) -> Option<Element> {
    if w.resumes {
        let act = TeamAct::ResumeWork(w.item.clone());
        return Some(button("btn Resume", word("team.resume"), act, Tone::Primary, Size::Sheet));
    }
    if standing == Standing::Held && !w.over && !w.test {
        let act = TeamAct::Resume;
        return Some(button("btn Resume", word("team.resume"), act, Tone::Primary, Size::Sheet));
    }
    if !w.done {
        return None;
    }
    let eval = |tone| {
        let act = TeamAct::Eval(w.item.clone());
        button("btn Eval", word("act.eval"), act, tone, Size::Sheet)
    };
    // While its Eval opens or reads, the running sign, which takes no click.
    let reading = w.read.now.as_ref().is_some_and(|e| e.found.is_none());
    if opening || reading {
        let running = button(
            "btn Eval",
            format!("● {}", word("act.eval")),
            TeamAct::Eval(w.item.clone()),
            Tone::Plain,
            Size::Sheet,
        );
        return Some(Element { action: None, ..running }.color(palette::TEAL));
    }
    // One Eval for each result, and Eval reads changed files: with an Eval
    // of this result, or no file, it has nothing to do.
    let settled = w.read.now.as_ref().is_some_and(|e| !e.failed) || w.files == Some(0);
    Some(match settled {
        true => Element { action: None, ..eval(Tone::Plain) }.style("opacity", "0.45"),
        false => eval(Tone::Primary),
    })
}

/// What was done of it, and its Eval opening.
fn opening_fact(w: &Work) -> Element {
    let fact = |layer: &str, name: &str, said: String, ink: &'static str| {
        div()
            .layer(format!("fact {layer}"))
            .flex_row()
            .items_baseline()
            .gap(8)
            .font_size(12)
            .child(span(word(name)).font_mono().font_size(10).font_weight(600).color(palette::DIM))
            .child(span(said).color(ink))
    };
    let done = fact("team.team_label", "team.team_label", w.steps_done(), palette::TEXT);
    let opens = format!("● {}", word("wait.opening_eval"));
    let opens = fact("eval.eval", "eval.eval", opens, palette::TEAL);
    div().layer("work facts").flex_row().gap(28).child(done).child(opens)
}

/// What was done of it, what its Eval found, and what the person decided.
fn facts(project: &Path, w: &Work) -> Element {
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
    let done = fact("team.team_label", w.steps_done(), palette::TEXT);
    let facts = div().layer("work facts").flex_row().gap(28).child(done);
    let Some(read) = &w.read.now else {
        let said = if w.files == Some(0) { "eval.no_file" } else { "eval.no_seal" };
        let none = || fact("eval.eval", word(said).into(), palette::TEXT);
        return facts.children(w.done.then(none));
    };
    let (said, ink) = match &read.found {
        Some(found) if read.failed => (format!("{found} ›"), palette::RED),
        Some(found) => (format!("{found} ›"), palette::BLUE_BORDER),
        None => (format!("● {}", word("eval.reading")), palette::TEAL),
    };
    let of_eval = fact("eval.eval", said, ink).role("button").on_click(opens(project, read));
    let seal = read.seal.clone().map(|s| fact("eval.seal", s, palette::TEXT));
    facts.child(of_eval).children(seal)
}

fn opens(project: &Path, e: &ItemEval) -> SheetAct {
    SheetAct::EvalView { project: project.to_path_buf(), eval: e.eval.clone() }
}

/// What its team said of it at its end.
fn result(said: &Said) -> Element {
    let who = [said.by.as_str(), said.when.as_str()];
    let who: Vec<&str> = who.into_iter().filter(|s| !s.is_empty()).collect();
    result_row("result", who.join(" · "), crate::markdown_view::message(&said.text))
}

fn result_row(layer: &str, label: String, words: Element) -> Element {
    let said = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(3)
        .child(section_label(label))
        .child(words);
    div().layer(layer).self_stretch().flex_row().gap(12).pad(12, 16).items_start().child(said)
}

/// A result it had before: what the person decided on it, and what its Eval
/// found, which it opens.
fn earlier(project: &Path, e: &ItemEval, at: String) -> Element {
    let mut parts: Vec<(String, Ink)> = Vec::new();
    if let Some(seal) = &e.seal {
        parts.push((format!("{seal} · "), Ink::Plain));
    }
    parts.push((e.found.clone().unwrap_or_default(), found_tone(e)));
    let label = fill("team.earlier_result", &[("at", &at)]);
    result_row("earlier result", label, toned(&parts).font_size(14))
        .on_click(opens(project, e))
        .child(div().shrink_0().font_size(12).color(palette::BLUE_BORDER).text("›"))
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
        .child(crate::markdown_view::inline(&g.text).font_size(14).color(colour(g.tone)))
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
    let open: crate::action::Action = match (g.pane, &g.session) {
        (Some(pane), _) => TeamAct::OpenPane { project, pane }.into(),
        (_, Some(session)) => {
            TreeAct::SelectAgent { project, session: session.clone(), pane: None }.into()
        }
        _ => return row,
    };
    let opens = row.on_click(crate::action::SheetAct::OpenAgent(Box::new(open)));
    opens.child(div().shrink_0().font_size(12).color(palette::BLUE_BORDER).text("›"))
}
