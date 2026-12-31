//! The Seal's dialog when its Eval left questions: one question at a time
//! (17.4, 17.29, 17.30), each answered before the next, then a review of
//! every answer with the decision and its reason (17.5), and only there
//! Seal. It takes the window's body. Picking an answer sends nothing; Seal
//! sends it all, once.

use std::path::Path;

use weft_core::export::NoteOn;
use weft_core::seal_questions::{
    Answering, Given, Question, answer_tone, answer_words, decision_tone,
};
use weft_core::words::{fill, word};

use crate::action::{BarAct, Focus};
use crate::app::SealAsking;
use crate::gpui::{Element, div, input_el, palette, rich, span};
use crate::icons::Icon;

/// The work an Eval read, as its Seal names it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sealed {
    pub title: String,
    /// `<agent>’s work to 11:24 · 3 files`.
    pub scope: String,
    pub agent: String,
}

impl Sealed {
    /// The title and how far it was read, in one line.
    pub fn line(&self) -> String {
        let parts = [self.title.as_str(), self.scope.as_str()];
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    pub fn agent(&self) -> &str {
        if self.agent.is_empty() { word("dialog.seal.agent") } else { &self.agent }
    }
}

pub struct SealProps<'a> {
    pub of: &'a Sealed,
    pub note: Option<&'a (NoteOn, bool)>,
    pub project: &'a Path,
    pub eval: &'a str,
    /// The decision picked, and its reason.
    pub picked: (&'a str, Option<&'a str>),
    pub asking: &'a SealAsking,
    /// What is typed in the own-words field.
    pub words: &'a str,
    /// The own-words field is open: picked, or with words in it.
    pub words_open: bool,
}

/// A tone's colours: its fill, its text on a tinted ground, and that ground.
pub fn tone(t: &str) -> (&'static str, &'static str, &'static str) {
    match t {
        "teal" => (palette::TEAL, palette::TEAL, palette::TEAL_BG),
        "blue" => (palette::BLUE_BORDER, palette::BLUE_BORDER, palette::SELECTED_BG),
        "amber" => (palette::AMBER_BORDER, palette::AMBER, palette::AMBER_BG),
        "red" => (palette::RED, palette::RED, palette::RED_BG),
        _ => (palette::MUTED, palette::MUTED, palette::SURFACE),
    }
}

/// Next before its question has an answer: the primary button at 45 %, as
/// the card dims it, over the dialog's ground.
const NEXT_WAITS_BG: &str = "#1f4882";
const NEXT_WAITS_LINE: &str = "#2e5483";

/// The column the question stands in, and the review's.
const QUESTION_WIDTH: u32 = 600;
const REVIEW_WIDTH: u32 = 720;

/// An answer's or a decision's dot, in its colour: the guideline's ●.
fn dot(colour: &str, size: u32) -> Element {
    span("●").shrink_0().font_size(size).color(colour)
}

fn gap(px: u32) -> Element {
    div().h(px).shrink_0()
}

pub fn render(props: &SealProps) -> Element {
    let a = &props.asking.answering;
    let col = match a.shown() {
        Some(q) => question(props, a, q),
        None => review(props, a),
    };
    div()
        .layer("Seal dialog")
        .self_stretch()
        .flex_1()
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .font_size(14)
        .style("line-height", "21px")
        .style("overflow-y", "auto")
        .child(div().self_stretch().flex_row().justify_center().pad(0, 16).child(col))
}

/// `Seal fix login`, what it counts, its close, and the thin line of progress.
fn head(props: &SealProps, counted: String, done: u32, width: u32) -> Vec<Element> {
    vec![
        div()
            .layer("seal head")
            .self_stretch()
            .flex_row()
            .items_center()
            .font_size(14)
            .color(palette::MUTED)
            // A work's title is the agent's words, of any length: it ends in an ellipsis before the count.
            .child(
                div()
                    .flex_1()
                    .style("min-width", "0")
                    .style("white-space", "nowrap")
                    .style("overflow", "hidden")
                    .style("text-overflow", "ellipsis")
                    .text(fill("seal.q.title", &[("title", &props.of.line())])),
            )
            .child(div().w(24).shrink_0())
            .child(span(counted).shrink_0())
            .child(div().w(24).shrink_0())
            .child(
                crate::ui::icon_only("btn Cancel", Icon::Close, word("seal.q.close"))
                    .on_click(BarAct::Cancel),
            ),
        gap(12),
        div()
            .layer("progress")
            .w(width)
            .h(2)
            .bg(palette::LINE)
            .child(div().w(done).h(2).bg(palette::BLUE_BORDER)),
    ]
}

/// What the person has answered to the question shown.
struct Answer<'a> {
    /// Words of their own are typed: they are the answer, whatever was picked.
    typed: bool,
    /// What was picked is one of the question's readings.
    reading: bool,
    given: Option<&'a Given>,
}

impl<'a> Answer<'a> {
    fn of(props: &SealProps, a: &'a Answering, q: &Question) -> Self {
        let given = a.given[a.at].as_ref();
        Answer {
            typed: q.answers().contains(&"words") && !props.words.trim().is_empty(),
            reading: q.is_reading(given),
            given,
        }
    }

    /// A reading or Not sure is the answer only while nothing is typed.
    fn is(&self, answer: &str) -> bool {
        !self.typed && !self.reading && self.given.is_some_and(|g| g.answer == answer)
    }

    fn is_reading(&self, reading: &str) -> bool {
        let words = self.given.and_then(|g| g.words.as_deref());
        !self.typed && self.reading && words == Some(reading)
    }

    /// The question has its answer: Next goes on.
    fn ready(&self) -> bool {
        self.typed || self.reading || self.given.is_some_and(|g| g.answer != "words")
    }
}

/// The question shown: where it comes from, the behaviour, why, what it
/// asks, and its answers; Back and Next.
fn question(props: &SealProps, a: &Answering, q: &Question) -> Element {
    let n = a.questions.len() as u32;
    let done = QUESTION_WIDTH * (a.at as u32 + 1) / n.max(1);
    let answer = Answer::of(props, a, q);
    let answers = q.answers().iter().map(|which| match *which {
        "words" => own_words(props, answer.typed),
        which => answer_row(which, answer.is(which)),
    });
    let readings = q.readings();
    let readings = readings.iter().enumerate().map(|(n, r)| reading_row(n, r, &answer));
    div()
        .layer("seal question")
        .w(QUESTION_WIDTH)
        .flex_col()
        .pad(56, 0)
        .children(head(props, a.counter(), done, QUESTION_WIDTH))
        .child(gap(48))
        .children(asked_about(q))
        .child(gap(32))
        .child(
            div()
                .layer("question label")
                .font_size(14)
                .font_weight(600)
                .color(palette::TEXT)
                .text(q.label()),
        )
        .child(gap(12))
        .child(
            div()
                .layer("answers")
                .self_stretch()
                .flex_col()
                .gap(8)
                .children(readings)
                .children(answers),
        )
        .child(gap(40))
        .child(question_acts(a.at == 0, answer.ready()))
}

/// What the question is about: how it was answered before, the behaviour, and
/// why it is asked.
fn asked_about(q: &Question) -> Vec<Element> {
    let mut about = Vec::new();
    if let Some(line) = q.before_line() {
        about.push(div().layer("asked before").font_size(14).color(palette::DIM).text(line));
        about.push(gap(8));
    }
    about.push(
        div()
            .layer("behaviour")
            .font_size(20)
            .style("line-height", "29px")
            .font_weight(600)
            .color(palette::TEXT)
            .text(q.behaviour.clone()),
    );
    // A decision asked again says which file changed; a question against a
    // rule shows the rule; either in the place of why.
    if let Some(rule) = q.rule() {
        about.extend([gap(12), crate::ui::rule_block(&rule.0, &rule.1)]);
    } else if let Some(changed) = q.changed_line() {
        let files = q.asked_before.as_ref().map(|b| b.changed.clone()).unwrap_or_default();
        let runs = crate::ui::mono_runs(&changed, &files, Some(palette::TEXT));
        let line = rich(changed, runs).layer("changed since");
        about.extend([gap(8), line.font_size(14).color(palette::MUTED)]);
    } else if let Some(why) = q.why.as_deref().filter(|w| !w.is_empty()) {
        let line = div().layer("why").font_size(14).color(palette::MUTED).text(why.to_string());
        about.extend([gap(8), line]);
    }
    about
}

/// The question's `n`th reading. It is a sentence: it wraps inside its row.
fn reading_row(n: usize, r: &str, answer: &Answer) -> Element {
    let (fill, _, _) = tone(answer_tone("words"));
    let on = answer.is_reading(r);
    div()
        .layer(format!("answer reading {n}"))
        .on_click(BarAct::SealReading(n))
        .aria_selected(on)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .style("min-height", "48px")
        .pad(12, 18)
        .bg(if on { fill } else { palette::SURFACE })
        .border(if on { fill } else { palette::LINE })
        .font_size(14)
        .font_weight(if on { 600 } else { 400 })
        .color(if on { palette::CANVAS } else { palette::TEXT })
        .child(dot(if on { palette::CANVAS } else { fill }, 10))
        .child(div().flex_1().style("min-width", "0").text(r.to_string()))
        .children(on.then(|| span("✓")))
}

/// Your own words…: an answer like the others, until picked opens its field.
fn own_words(props: &SealProps, typed: bool) -> Element {
    let (fill, _, _) = tone(answer_tone("words"));
    if !props.words_open {
        return div()
            .layer("answer words")
            .on_click(BarAct::SealAnswer("words".to_string()))
            .aria_selected(false)
            .self_stretch()
            .flex_row()
            .items_center()
            .gap(12)
            .h(48)
            .pad(0, 18)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .font_size(14)
            .color(palette::TEXT)
            .child(dot(fill, 10))
            .child(span(answer_words("words")));
    }
    div()
        .layer("answer words")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .h(48)
        .pad(0, 18)
        .bg(palette::SURFACE)
        .border(if typed { fill } else { palette::LINE })
        .child(dot(fill, 10))
        .child(
            input_el(Focus::SealWords)
                .flex_1()
                .font_size(14)
                .placeholder(answer_words("words"))
                .text(props.words.to_string()),
        )
}

/// One of the question's fixed answers.
fn answer_row(answer: &str, on: bool) -> Element {
    let (fill, _, _) = tone(answer_tone(answer));
    div()
        .layer(format!("answer {answer}"))
        .on_click(BarAct::SealAnswer(answer.to_string()))
        .aria_selected(on)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .h(48)
        .pad(0, 18)
        .bg(if on { fill } else { palette::SURFACE })
        .border(if on { fill } else { palette::LINE })
        .font_size(14)
        .font_weight(if on { 600 } else { 400 })
        .color(if on { palette::CANVAS } else { palette::TEXT })
        .child(dot(if on { palette::CANVAS } else { fill }, 10))
        .child(span(answer_words(answer)))
        .children(on.then(|| div().flex_1()))
        .children(on.then(|| span("✓")))
}

/// Back, not before the first question, and Next, once the question has its
/// answer.
fn question_acts(first: bool, ready: bool) -> Element {
    let next = div()
        .layer("btn Next")
        .shrink_0()
        .pad(7, 24)
        .font_weight(600)
        .font_size(13)
        .style("line-height", "18px")
        .color(palette::CANVAS)
        .child(span(word("seal.q.next")));
    let next = if ready {
        next.on_click(BarAct::SealNext).bg(palette::BLUE).border(palette::BLUE_BORDER)
    } else {
        next.bg(NEXT_WAITS_BG).border(NEXT_WAITS_LINE)
    };
    let back = span(word("seal.q.back")).layer("btn Back").font_size(13).color(if first {
        palette::DIM
    } else {
        palette::BLUE_BORDER
    });
    let back = if first { back } else { back.on_click(BarAct::SealBack) };

    div()
        .layer("seal question acts")
        .self_stretch()
        .flex_row()
        .items_center()
        .child(back)
        .child(div().flex_1())
        .child(next)
}

/// What an answer is shown as: its words, or the person's own in quotes.
fn said(answer: &str, words: Option<&str>) -> String {
    match words {
        Some(w) if answer == "words" => format!("“{w}”"),
        _ => answer_words(answer),
    }
}

/// Every answer, each with Change; then the decision and its reason, and Seal.
fn review(props: &SealProps, a: &Answering) -> Element {
    let rows = a.questions.iter().zip(&a.given).enumerate();
    let rows = rows.map(|(i, (q, g))| review_row(i, q, g.as_ref()));
    let (selected, reason) = props.picked;
    let label =
        |key: &str| div().w(72).shrink_0().font_size(14).color(palette::MUTED).text(word(key));
    let reasons = reason_chips(props.project, props.eval, selected, reason);
    div()
        .layer("seal review")
        .w(REVIEW_WIDTH)
        .flex_col()
        .pad(36, 0)
        .children(head(
            props,
            fill("seal.q.all_answered", &[("n", &a.questions.len().to_string())]),
            REVIEW_WIDTH,
            REVIEW_WIDTH,
        ))
        .child(gap(24))
        .child(
            div()
                .font_size(20)
                .style("line-height", "30px")
                .font_weight(600)
                .color(palette::TEXT)
                .text(word("seal.q.your_answers")),
        )
        .child(gap(8))
        .child(
            div()
                .layer("every answer")
                .self_stretch()
                .flex_col()
                .border_top(palette::LINE)
                .children(rows),
        )
        .child(gap(10))
        .child(
            div()
                .layer("decision")
                .flex_row()
                .items_center()
                .gap(16)
                .child(label("seal.q.decision"))
                .child(decision_chips(props.project, props.eval, selected)),
        )
        .children(reasons.map(|chips| {
            div()
                .layer("reason, optional")
                .flex_row()
                .items_center()
                .gap(16)
                .style("padding", "10px 0 0")
                .child(label("seal.q.why"))
                .child(chips)
                .child(span(word("dialog.seal.optional")).font_size(12).color(palette::DIM))
        }))
        .children(props.note.map(|note| {
            div()
                .layer("git note")
                .flex_row()
                .items_center()
                .gap(16)
                .style("padding", "10px 0 0")
                .child(label("seal.q.git"))
                .child(note_tick(note))
        }))
        .child(gap(28))
        .child(review_acts(props, a))
}

/// The `i`th question with its answer, which Change takes the person back to.
fn review_row(i: usize, q: &Question, g: Option<&Given>) -> Element {
    let (answer, words) = g.map_or(("not_sure", None), |g| (g.answer.as_str(), g.words.as_deref()));
    let (_, text, ground) = tone(answer_tone(answer));
    // Words of any length wrap inside the answer's column, never over the question.
    let pill = div()
        .layer(format!("answer pill {i}"))
        .flex_row()
        .items_center()
        .gap(6)
        .pad(2, 10)
        .style("min-width", "0")
        .style("flex-shrink", "1")
        .bg(ground)
        .border(text)
        .font_size(14)
        .style("line-height", "20px")
        .font_weight(600)
        .color(text)
        .child(dot(text, 8))
        .child(div().style("min-width", "0").style("flex-shrink", "1").text(said(answer, words)));
    div()
        .layer(format!("review {i}"))
        .self_stretch()
        .flex_row()
        .items_start()
        .gap(24)
        .pad(12, 0)
        .border_bottom(palette::LINE)
        .child(
            div()
                .layer(format!("review text {i}"))
                .flex_1()
                .flex_col()
                .style("min-width", "0px")
                .child(div().font_size(14).color(palette::TEXT).text(q.behaviour.clone()))
                .children(q.before_line().map(|l| div().font_size(14).color(palette::DIM).text(l))),
        )
        .child(
            div()
                .w(if words.is_some() { 340 } else { 240 })
                .shrink_0()
                .flex_row()
                .justify_end()
                .items_start()
                .gap(12)
                .child(pill)
                .child(
                    crate::ui::icon_only(
                        format!("btn Change {i}"),
                        Icon::Edit,
                        word("seal.q.change"),
                    )
                    .on_click(BarAct::SealChange(i)),
                ),
        )
}

/// Back, what the Seal records, and Seal.
fn review_acts(props: &SealProps, a: &Answering) -> Element {
    let (selected, reason) = props.picked;
    let records = fill("seal.q.records", &[("agent", props.of.agent())]);
    let seal = div()
        .layer("btn Seal")
        .shrink_0()
        .pad(7, 28)
        .bg(palette::BLUE)
        .border(palette::BLUE_BORDER)
        .font_weight(600)
        .font_size(13)
        .style("line-height", "18px")
        .color(palette::CANVAS)
        .text(word("act.seal"));
    // Seal is there only once every question has an answer.
    let seal = a.may_seal().then(|| {
        seal.on_click(BarAct::ConfirmSeal {
            project: props.project.to_path_buf(),
            eval: props.eval.to_string(),
            disposition: selected.to_string(),
            reason: reason.map(str::to_string),
        })
    });

    div()
        .layer("seal acts")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(16)
        .child(
            span(word("seal.q.back"))
                .layer("btn Back")
                .on_click(BarAct::SealBack)
                .font_size(13)
                .color(palette::BLUE_BORDER),
        )
        .child(div().flex_1())
        .child(span(records).font_size(14).color(palette::DIM))
        .children(seal)
}

/// A word as a choice starts it, as the web app's: `accepted` → `Accepted`.
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The tick for a Git note of this Seal, and the commit it would go on.
pub fn note_tick((on, ticked): &(NoteOn, bool)) -> Element {
    let ground = if *ticked { palette::BLUE } else { palette::SURFACE };
    let line = if *ticked { palette::BLUE_BORDER } else { palette::LINE };
    div()
        .layer("tick git note")
        .on_click(BarAct::SealNote)
        .aria_selected(*ticked)
        .flex_row()
        .items_center()
        .gap(10)
        .font_size(14)
        .child(
            div()
                .w(18)
                .h(18)
                .shrink_0()
                .flex_row()
                .items_center()
                .justify_center()
                .bg(ground)
                .border(line)
                .font_size(12)
                .color(palette::CANVAS)
                .children(ticked.then(|| span("✓"))),
        )
        .child(span(word("seal.note")))
        .child(span(on.said("seal.note_on")).color(palette::DIM))
}

/// The decision, each in its own colour: the one picked fills with it, the
/// others are outlined with a dot of theirs.
pub fn decision_chips(project: &Path, eval: &str, selected: &str) -> Element {
    let chip = |(i, d): (usize, &&str)| {
        let on = selected == *d;
        let (fill, _, _) = tone(decision_tone(d));
        let chip = div()
            .layer(format!("disposition {d}"))
            .on_click(BarAct::PickDisposition {
                project: project.to_path_buf(),
                eval: eval.to_string(),
                disposition: d.to_string(),
            })
            .aria_selected(on)
            .flex_row()
            .items_center()
            .gap(8)
            .h(34)
            .pad(0, 14)
            .bg(if on { fill } else { palette::SURFACE })
            .font_size(14)
            .font_weight(if on { 600 } else { 400 })
            .color(if on { palette::CANVAS } else { palette::MUTED })
            .child(dot(if on { palette::CANVAS } else { fill }, 8))
            .child(span(capital(&weft_core::tree::decision(d))));
        if i == 0 { chip } else { chip.border_left(palette::LINE) }
    };
    div()
        .layer("decisions")
        .flex_row()
        .border(palette::LINE)
        .style("overflow", "hidden")
        .children(weft_core::tree::DISPOSITIONS.iter().enumerate().map(chip))
}

/// The optional reasons of a decision that is not a yes: the one picked in
/// its decision's colour, the others plain.
pub fn reason_chips(
    project: &Path,
    eval: &str,
    selected: &str,
    picked: Option<&str>,
) -> Option<Element> {
    let reasons = weft_core::tree::reasons(selected);
    if reasons.is_empty() {
        return None;
    }
    let (_, text, ground) = tone(decision_tone(selected));
    let chip = |(i, r): (usize, &&str)| {
        let on = picked == Some(*r);
        let chip = div()
            .layer(format!("reason {r}"))
            .on_click(BarAct::PickReason {
                project: project.to_path_buf(),
                eval: eval.to_string(),
                disposition: selected.to_string(),
                reason: (!on).then(|| r.to_string()),
            })
            .aria_selected(on)
            .h(34)
            .flex_row()
            .items_center()
            .pad(0, 14)
            .bg(if on { ground } else { palette::SURFACE })
            .font_size(14)
            .font_weight(if on { 600 } else { 400 })
            .color(if on { text } else { palette::MUTED })
            .text(capital(word(&format!("seal.r.{r}"))));
        if i == 0 { chip } else { chip.border_left(palette::LINE) }
    };
    Some(
        div()
            .layer("reasons")
            .flex_row()
            .border(palette::LINE)
            .style("overflow", "hidden")
            .children(reasons.iter().enumerate().map(chip)),
    )
}
