//! The Seal's questions on the desktop: read once when the Seal opens, one
//! at a time, each answered before the next, a review of every answer, and
//! only there Seal, which sends the answers with the decision.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::ask::{Draft, SealAnswer};
use weft_proto::Call;

use super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{BarAct, Focus, SheetAct};
use crate::gpui::{Element, palette};

fn weft() -> PathBuf {
    PathBuf::from("/work/weft")
}

/// What evl_3 left for its Seal: one asked before, one in the person's words.
fn two_questions() -> Value {
    json!({"questions": [
        {"id": "q1", "ask": "did_you_want",
         "behaviour": "The sign-in page remembers the last email address typed on this device.",
         "why": "You weren't sure last time, so it's asked again.",
         "asked_before": {"decision": "sel_1/d1", "seal": "sel_1", "date": "2026-11-10"}},
        {"id": "q2", "ask": "what_did_you_mean",
         "behaviour": "What you meant by “show an error”."}
    ], "eval": "evl_3"})
}

/// Open the Seal on health endpoint's work and answer its read of the
/// questions with `questions`.
fn open_seal(app: &mut WeftDesktopApp, wire: &mut Wire, questions: Value) {
    app.dispatch(SheetAct::Seal { project: weft(), eval: "evl_3".into() });
    // What was asked before it, the test's own, is passed over.
    let id = loop {
        match wire.call() {
            (id, Call::Read { what, unit, .. }) if what == "questions" => {
                assert_eq!(unit, "evl_3", "the Seal reads its Eval's questions");
                break id;
            }
            _ => continue,
        }
    };
    wire.answer(id, questions);
    pumped(app, |a| {
        !matches!(
            a.dialogs.bar,
            BottomBarState::SealDisposition { questions: SealQuestions::Reading, .. }
        )
    });
}

/// The Seal opened on work whose Eval asked more than a short window holds.
pub(crate) fn many_questions(app: &mut WeftDesktopApp, wire: &mut Wire) {
    let questions: Vec<Value> = (0..12)
        .map(|n| {
            json!({"id": format!("q{n}"), "ask": "did_you_want",
                   "behaviour": format!("Behaviour {n}: the sign-in page remembers the last email.")})
        })
        .collect();
    open_seal(app, wire, json!({"questions": questions, "eval": "evl_3"}));
}

/// A real Eval's questions: each asks what the person meant, with the two
/// ways the question reader read their words.
fn meant() -> Value {
    json!({"questions": [
        {"id": "q1", "ask": "what_did_you_mean",
         "behaviour": "The initial critique of the four game concepts is not saved in the project alongside the research report and revised concepts.",
         "quote": "Done when you hand back specific flaws per concept.",
         "readings": [
             "Handing back the initial critique in conversation was enough, without saving it in the project.",
             "The initial critique listing each concept's flaws and suggested scope cuts needed to be saved as a permanent document in the project."
         ]},
        {"id": "q2", "ask": "what_did_you_mean",
         "behaviour": "There is no step-by-step record showing whether project documents stayed untouched during the initial concept review.",
         "readings": ["Avoiding edits was enough.", "A saved per-step log was needed."]}
    ], "eval": "evl_3"})
}

const LONG_WORDS: &str = "cannot enforce the read-only files, focus on the final result only, and keep every later review of this project the same way";

/// The Seal on `meant`'s questions, the first answered by its second
/// reading, the second in long words of the person's own, on the review.
pub(crate) fn long_answers(app: &mut WeftDesktopApp, wire: &mut Wire) {
    open_seal(app, wire, meant());
    app.dispatch(BarAct::SealReading(1));
    app.dispatch(BarAct::SealNext);
    app.typing.seal_words.paste(LONG_WORDS);
    app.dispatch(BarAct::SealNext);
}

/// The Seal opened on work whose Eval asked nothing: today's dialog.
pub(crate) fn no_questions(app: &mut WeftDesktopApp, wire: &mut Wire) {
    open_seal(app, wire, json!({"questions": [], "eval": "evl_3"}));
}

fn seals(wire: &mut Wire) -> Vec<(Option<String>, Option<Draft>)> {
    wire.calls()
        .into_iter()
        .filter_map(|(_, c)| match c {
            Call::Act { act, text, draft, .. } if act == "seal" => Some((text, draft)),
            _ => None,
        })
        .collect()
}

fn dialog(app: &WeftDesktopApp) -> Element {
    app.render().find_layer("Seal dialog").expect("the Seal's dialog").clone()
}

fn every(el: &Element) -> Vec<&Element> {
    let mut out = vec![el];
    for c in &el.children {
        out.extend(every(c));
    }
    out
}

fn colour(el: &Element) -> Option<&str> {
    el.styles.iter().find(|(k, _)| k == "color").map(|(_, v)| v.as_str())
}

fn background(el: &Element) -> Option<&str> {
    el.styles.iter().find(|(k, _)| k == "background").map(|(_, v)| v.as_str())
}

fn confirm(disposition: &str, reason: Option<&str>) -> BarAct {
    BarAct::ConfirmSeal {
        project: weft(),
        eval: "evl_3".into(),
        disposition: disposition.into(),
        reason: reason.map(str::to_string),
    }
}

#[test]
fn the_seal_reads_its_evals_questions_once_and_waits_for_them() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::Seal { project: weft(), eval: "evl_3".into() });
    let (id, call) = wire.call();
    assert!(
        matches!(&call, Call::Read { what, unit, .. } if what == "questions" && unit == "evl_3")
    );
    // While they are read, nothing can be sealed.
    let dom = app.render();
    assert!(dom.find_layer("btn Seal").is_none(), "no Seal while the questions are read");
    assert!(dom.all_text().contains("Reading what to ask you"), "{}", dom.all_text());
    app.dispatch(confirm("accepted", None));
    assert!(seals(&mut wire).is_empty(), "nothing is sealed while the questions are read");

    wire.answer(id, two_questions());
    pumped(&mut app, |a| a.seal_asking().is_some());
    let text = dialog(&app).all_text();
    for said in [
        "Seal health endpoint",
        "Question 1 of 2",
        "Asked before · not sure on 10 Nov",
        "The sign-in page remembers the last email address typed on this device.",
        "You weren't sure last time, so it's asked again.",
        "Did you want this?",
        "I wanted this",
        "Not wanted",
        "Not sure",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    // It takes the window's body: no tree beside it, no bar under it.
    let dom = app.render();
    assert!(dom.find_layer("tree").is_none());
    assert!(dom.find_layer("Seal disposition bar").is_none());
    // Drawn again, it is not read again.
    app.render();
    app.dispatch(BarAct::SealAnswer("wanted".into()));
    let reads = wire.calls().into_iter().filter(|(_, c)| matches!(c, Call::Read { .. })).count();
    assert_eq!(reads, 0, "the questions are read once");
}

#[test]
fn each_answer_is_picked_without_sending_and_next_waits_for_one() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_seal(&mut app, &mut wire, two_questions());

    // Next is not offered, and refused, until there is an answer.
    let next = dialog(&app).find_layer("btn Next").unwrap().clone();
    assert!(next.action.is_none(), "Next waits for an answer");
    assert_eq!(next.all_text(), "Next", "the button says what it does, waiting or not");
    app.dispatch(BarAct::SealNext);
    assert!(dialog(&app).all_text().contains("Question 1 of 2"));

    app.dispatch(BarAct::SealAnswer("not_wanted".into()));
    assert!(wire.calls().is_empty(), "an answer picked sends nothing");
    let d = dialog(&app);
    let picked = d.find_layer("answer not_wanted").unwrap();
    assert_eq!(picked.aria_selected, Some(true));
    assert_eq!(background(picked), Some(palette::AMBER_BORDER), "Not wanted fills with amber");
    assert!(picked.all_text().contains('✓'));
    assert_eq!(d.find_layer("answer wanted").unwrap().aria_selected, Some(false));
    assert!(d.find_layer("btn Next").unwrap().action.is_some());

    // The own-words question: its field takes the keyboard, and Next waits for words or Not sure.
    app.dispatch(BarAct::SealNext);
    let text = dialog(&app).all_text();
    assert!(text.contains("Question 2 of 2") && text.contains("What did you mean?"), "{text}");
    assert_eq!(app.typing.focus, Focus::SealWords);
    assert!(dialog(&app).find_layer("btn Next").unwrap().action.is_none());
    app.dispatch(BarAct::SealNext);
    assert!(dialog(&app).all_text().contains("Question 2 of 2"), "no answer, no Next");
    app.dispatch(BarAct::SealAnswer("not_sure".into()));
    assert!(dialog(&app).find_layer("btn Next").unwrap().action.is_some(), "Not sure counts");
    app.typing.seal_words.paste("A short message under the field.");
    let d = dialog(&app);
    assert_eq!(
        d.find_layer("answer not_sure").unwrap().aria_selected,
        Some(false),
        "words typed are the answer"
    );
    // Back keeps what was answered.
    app.dispatch(BarAct::SealBack);
    assert_eq!(dialog(&app).find_layer("answer not_wanted").unwrap().aria_selected, Some(true));
    assert_ne!(app.typing.focus, Focus::SealWords);
    assert!(wire.calls().is_empty(), "still nothing sent");
}

#[test]
fn the_review_shows_every_answer_in_its_colour_and_seal_sends_them_all() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_seal(&mut app, &mut wire, two_questions());
    app.dispatch(BarAct::SealAnswer("not_wanted".into()));
    app.dispatch(BarAct::SealNext);
    app.typing.seal_words.paste("A short message under the field, in red.");
    // Seal is not there before the review, and refused if asked.
    assert!(dialog(&app).find_layer("btn Seal").is_none());
    app.dispatch(confirm("accepted", None));
    assert!(seals(&mut wire).is_empty(), "no Seal before every question is answered");
    app.dispatch(BarAct::SealNext);

    let d = dialog(&app);
    let text = d.all_text();
    for said in [
        "Your answers",
        "All 2 answered",
        "Asked before · not sure on 10 Nov",
        "Records your decision and these answers. Nothing is sent to its agent.",
        "Decision",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let pill = d.find_layer("answer pill 0").unwrap();
    assert!(pill.all_text().contains("Not wanted"));
    assert_eq!(colour(pill), Some(palette::AMBER), "not wanted is said in amber");
    let pill = d.find_layer("answer pill 1").unwrap();
    assert!(pill.all_text().contains("“A short message under the field, in red.”"));
    assert_eq!(colour(pill), Some(palette::BLUE_BORDER), "own words in blue");
    for el in every(d.find_layer("every answer").unwrap()) {
        for (k, v) in &el.styles {
            assert!(!v.contains(palette::RED), "no answer is red: {k} {:?}", el.layer_name);
        }
    }

    // Change goes back to that question, its answer kept, and Next comes back.
    app.dispatch(BarAct::SealChange(0));
    let d = dialog(&app);
    assert!(d.all_text().contains("Question 1 of 2"));
    assert_eq!(d.find_layer("answer not_wanted").unwrap().aria_selected, Some(true));
    app.dispatch(BarAct::SealAnswer("wanted".into()));
    app.dispatch(BarAct::SealNext);
    assert_eq!(app.typing.seal_words.text(), "A short message under the field, in red.");
    app.dispatch(BarAct::SealNext);
    let pill = dialog(&app).find_layer("answer pill 0").unwrap().clone();
    assert!(pill.all_text().contains("I wanted this"));
    assert_eq!(colour(&pill), Some(palette::TEAL));

    // The decision in its colour; a reject's reason takes it.
    let (project, eval) = (weft(), "evl_3".to_string());
    app.dispatch(BarAct::PickDisposition {
        project: project.clone(),
        eval: eval.clone(),
        disposition: "rejected".into(),
    });
    app.dispatch(BarAct::PickReason {
        project,
        eval,
        disposition: "rejected".into(),
        reason: Some("not_what_i_asked".into()),
    });
    let d = dialog(&app);
    assert!(d.find_layer("answer pill 0").is_some(), "a decision keeps the answers");
    assert_eq!(background(d.find_layer("disposition rejected").unwrap()), Some(palette::RED));
    assert_eq!(
        d.find_layer("disposition rejected").unwrap().all_text(),
        "● Rejected",
        "a choice starts with a capital, as on the web"
    );
    assert_eq!(colour(d.find_layer("reason not_what_i_asked").unwrap()), Some(palette::RED));
    assert_eq!(d.find_layer("reason not_what_i_asked").unwrap().all_text(), "Not what I asked");
    assert_eq!(colour(d.find_layer("reason wrong_approach").unwrap()), Some(palette::MUTED));
    let seal = d.find_layer("btn Seal").expect("Seal, on the review").clone();
    assert!(wire.calls().is_empty(), "nothing sent before Seal");

    app.dispatch(seal.action.clone().expect("Seal acts"));
    let sent = seals(&mut wire);
    assert_eq!(sent.len(), 1, "one Seal");
    let (text, draft) = sent[0].clone();
    assert_eq!(text.as_deref(), Some("rejected"));
    let draft = draft.expect("a draft");
    assert_eq!(draft.reason.as_deref(), Some("not_what_i_asked"));
    let answers = draft.answers.expect("the answers go with the Seal");
    assert_eq!(answers.len(), 2);
    assert_eq!(
        (answers[0].question.as_str(), answers[0].answer.as_str(), answers[0].words.as_deref()),
        ("q1", "wanted", None)
    );
    assert_eq!(
        answers[1],
        SealAnswer {
            question: "q2".into(),
            answer: "words".into(),
            words: Some("A short message under the field, in red.".into()),
            ms: answers[1].ms,
        }
    );
    assert!(answers.iter().all(|a| a.ms.is_some()), "each answer's time: {answers:?}");
    assert_eq!(app.dialogs.bar, BottomBarState::None);
    assert_ne!(app.typing.focus, Focus::SealWords);
}

#[test]
fn a_seal_whose_eval_asked_nothing_goes_as_it_always_has() {
    let (_tmp, mut app, mut wire) = wired_app();
    no_questions(&mut app, &mut wire);
    let dom = app.render();
    assert!(dom.find_layer("Seal dialog").is_none());
    let bar = dom.find_layer("Seal disposition bar").expect("today's dialog").all_text();
    for said in ["Seal this work?", "DECISION", "Nothing is sent to its agent."] {
        assert!(bar.contains(said), "{said} in {bar}");
    }
    assert!(!bar.contains("VERDICT"), "no verdict line: {bar}");
    // Its decisions take their colours too.
    assert_eq!(background(dom.find_layer("disposition accepted").unwrap()), Some(palette::TEAL));
    app.dispatch(confirm("accepted", None));
    let sent = seals(&mut wire);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.as_ref().and_then(|d| d.answers.clone()), None, "no answers to send");
}

#[test]
fn a_question_read_refused_leaves_the_seal_as_it_always_was_and_says_why() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::Seal { project: weft(), eval: "evl_3".into() });
    let (id, _) = wire.call();
    // While they are read, the Seal says so.
    let reading = app.render().find_layer("Seal disposition bar").unwrap().clone();
    assert!(reading.find_layer("breathing dot").is_some());
    assert!(reading.all_text().contains(words::word("seal.q.reading")));
    wire.refuse(id, "RingFrame would not say");
    pumped(&mut app, |a| {
        matches!(
            a.dialogs.bar,
            BottomBarState::SealDisposition { questions: SealQuestions::Unread(_), .. }
        )
    });
    let bar = app.render();
    assert!(bar.find_layer("btn Seal").is_some(), "it seals as with no questions");
    let failed = bar.find_layer("failed").expect("why, where the questions would be");
    assert!(failed.all_text().contains("RingFrame said no"));
    // Try again reads them again.
    app.dispatch(SheetAct::TryAgain {
        project: weft(),
        then: crate::daemon::Then::Questions { eval: "evl_3".into() },
    });
    let (_, call) = wire.call();
    assert!(matches!(call, Call::Read { ref what, .. } if what == "questions"), "{call:?}");
    assert!(matches!(
        app.dialogs.bar,
        BottomBarState::SealDisposition { questions: SealQuestions::Reading, .. }
    ));
}

#[test]
fn the_seals_questions_use_only_what_the_window_draws() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_seal(&mut app, &mut wire, two_questions());
    let mut screens = vec![app.render()];
    app.dispatch(BarAct::SealAnswer("not_sure".into()));
    screens.push(app.render());
    app.dispatch(BarAct::SealNext);
    app.dispatch(BarAct::SealAnswer("not_sure".into()));
    app.dispatch(BarAct::SealNext);
    screens.push(app.render());
    let radii = [format!("{}px", palette::RADIUS_CONTROL), format!("{}px", palette::RADIUS_PANEL)];
    for screen in &screens {
        for el in every(screen) {
            for (k, v) in &el.styles {
                assert!(
                    crate::window::STYLES.contains(&k.as_str()),
                    "{:?} uses {k}",
                    el.layer_name
                );
                assert!(
                    k != "border-radius" || radii.contains(v),
                    "{:?} rounds by {v}",
                    el.layer_name
                );
            }
        }
    }
}

/// A question against a rule says so above its behaviour and shows the rule
/// in the place of why; a decision asked again because its file changed says
/// which file, in the place of why; the review says where each comes from.
#[test]
fn a_question_against_a_rule_and_one_asked_again_say_why_they_are_asked() {
    let (_tmp, mut app, mut wire) = wired_app();
    let questions = json!({"questions": [
        {"id": "q1", "ask": "did_you_want",
         "behaviour": "The email typed at sign-in is written to the server log.",
         "why": "Nothing you asked for says to.",
         "rules": [{"source": "./AGENTS.md@3f2a9c1",
                    "quote": "Never write a person’s email or password to a log."}]},
        {"id": "q2", "ask": "did_you_want",
         "behaviour": "A session ends after 1 hour without activity.",
         "why": "You wanted this before.",
         "asked_before": {"decision": "sel_1/d2", "seal": "sel_1", "date": "2026-11-03",
                          "answer": "wanted", "stale": true, "changed": ["src/session.rs"]}}
    ], "eval": "evl_3"});
    open_seal(&mut app, &mut wire, questions);

    let d = dialog(&app);
    let above = d.find_layer("asked before").expect("the quiet line").all_text();
    assert_eq!(above, words::word("seal.q.against_rule"));
    let rule = d.find_layer("the rule").expect("the rule").all_text();
    assert_eq!(rule, "AGENTS.md “Never write a person’s email or password to a log.”");
    assert!(d.find_layer("why").is_none(), "the rule says why");
    assert!(d.find_layer("changed since").is_none());
    let said = d.all_text();
    let at = |s: &str| said.find(s).unwrap_or_else(|| panic!("{s} in {said}"));
    assert!(at("written to the server log") < at("AGENTS.md"), "{said}");
    assert!(at("AGENTS.md") < at("Did you want this?"), "{said}");

    app.dispatch(BarAct::SealAnswer("not_wanted".into()));
    app.dispatch(BarAct::SealNext);
    let d = dialog(&app);
    assert_eq!(d.find_layer("asked before").unwrap().all_text(), "Asked before · wanted on 3 Nov");
    let changed = d.find_layer("changed since").expect("which file changed");
    assert_eq!(changed.all_text(), "src/session.rs has changed since, so it’s asked again.");
    let text = changed.text.clone().unwrap();
    let mono: Vec<&str> =
        changed.runs.iter().filter(|(_, r)| r.mono).map(|(r, _)| &text[r.clone()]).collect();
    assert_eq!(mono, ["src/session.rs"], "a file name is set as a path is");
    assert!(d.find_layer("why").is_none() && d.find_layer("the rule").is_none());

    // The review: each behaviour with where it comes from.
    app.dispatch(BarAct::SealAnswer("wanted".into()));
    app.dispatch(BarAct::SealNext);
    let d = dialog(&app);
    let first = d.find_layer("review 0").unwrap().all_text();
    assert!(first.contains("written to the server log. Against a rule of this project"), "{first}");
    let second = d.find_layer("review 1").unwrap().all_text();
    assert!(second.contains("without activity. Asked before · wanted on 3 Nov"), "{second}");
}

/// A question without a rule or a changed file reads as it always did.
#[test]
fn a_question_asked_for_the_first_time_keeps_its_why() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_seal(&mut app, &mut wire, two_questions());
    let d = dialog(&app);
    assert_eq!(
        d.find_layer("why").expect("why").all_text(),
        "You weren't sure last time, so it's asked again."
    );
    assert!(d.find_layer("the rule").is_none() && d.find_layer("changed since").is_none());
}

#[test]
fn what_the_person_meant_offers_each_reading_and_sends_the_one_picked_as_their_words() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_seal(&mut app, &mut wire, meant());
    let d = dialog(&app);
    let readings = meant()["questions"][0]["readings"].clone();
    for n in 0..2 {
        let row = d.find_layer(&format!("answer reading {n}")).expect("each reading is an answer");
        assert_eq!(row.all_text(), format!("● {}", readings[n].as_str().unwrap()));
        assert_eq!(row.aria_selected, Some(false));
    }
    assert!(d.find_layer("answer not_sure").is_some());
    assert!(d.find_layer("btn Next").unwrap().action.is_none());
    // Your own words… is an answer like the others; picked, it opens its field.
    let own = d.find_layer("answer words").unwrap();
    assert_eq!(own.all_text(), "● Your own words…");
    assert!(own.action.is_some());
    assert_ne!(app.typing.focus, Focus::SealWords, "the field waits to be picked");
    app.dispatch(BarAct::SealAnswer("words".into()));
    assert_eq!(app.typing.focus, Focus::SealWords);
    assert!(dialog(&app).find_layer("answer words").unwrap().action.is_none(), "now a field");

    // A reading picked closes it.
    app.dispatch(BarAct::SealReading(1));
    assert_ne!(app.typing.focus, Focus::SealWords);
    assert!(wire.calls().is_empty(), "a reading picked sends nothing");
    let d = dialog(&app);
    assert_eq!(d.find_layer("answer reading 1").unwrap().aria_selected, Some(true));
    assert_eq!(d.find_layer("answer not_sure").unwrap().aria_selected, Some(false));
    assert!(d.find_layer("btn Next").unwrap().action.is_some(), "a reading is an answer");
    app.dispatch(BarAct::SealNext);
    app.dispatch(BarAct::SealAnswer("words".into()));
    app.typing.seal_words.paste(LONG_WORDS);
    app.dispatch(BarAct::SealNext);
    let pill = dialog(&app).find_layer("answer pill 0").unwrap().clone();
    assert!(pill.all_text().contains(readings[1].as_str().unwrap()));

    // Back to it from the review: the reading still picked, the field empty.
    app.dispatch(BarAct::SealChange(0));
    assert_eq!(dialog(&app).find_layer("answer reading 1").unwrap().aria_selected, Some(true));
    assert_eq!(app.typing.seal_words.text(), "");
    app.dispatch(BarAct::SealNext);
    assert_eq!(app.typing.seal_words.text(), LONG_WORDS, "typed words come back");
    app.dispatch(BarAct::SealNext);

    let seal = dialog(&app).find_layer("btn Seal").expect("Seal").clone();
    app.dispatch(seal.action.clone().unwrap());
    let answers = seals(&mut wire)[0].1.clone().unwrap().answers.unwrap();
    let said: Vec<_> = answers.iter().map(|a| (a.answer.as_str(), a.words.as_deref())).collect();
    assert_eq!(said, [("words", readings[1].as_str()), ("words", Some(LONG_WORDS))]);
}

/// A Git note is asked for with one Seal, on the commit named beside its
/// tick, and never without one to go on.
#[test]
fn a_seal_asks_for_a_git_note_only_when_ticked_and_only_for_itself() {
    let (_tmp, mut app, mut wire) = wired_app();
    let none = json!({"questions": [], "eval": "evl_3"});
    let committed =
        json!({"questions": [], "git": {"commit": "3f2a91c0d4", "repo": "weft"}, "eval": "evl_3"});
    let bar = |app: &WeftDesktopApp| {
        app.render().find_layer("Seal disposition bar").expect("the Seal's dialog").clone()
    };
    open_seal(&mut app, &mut wire, none);
    assert!(bar(&app).find_layer("tick git note").is_none(), "no commit holds it");

    open_seal(&mut app, &mut wire, committed.clone());
    let tick = bar(&app).find_layer("tick git note").expect("its tick").clone();
    assert!(tick.all_text().contains("to 3f2a91c in weft"), "{}", tick.all_text());
    assert_eq!(tick.aria_selected, Some(false));
    app.dispatch(tick.action.clone().unwrap());
    assert_eq!(bar(&app).find_layer("tick git note").unwrap().aria_selected, Some(true));
    let asked = |app: &mut WeftDesktopApp, wire: &mut Wire| {
        app.dispatch(confirm("accepted", None));
        loop {
            if let (id, Call::Act { act, draft, .. }) = wire.call()
                && act == "seal"
            {
                wire.answer(id, json!({}));
                pumped(app, |a| a.acts.is_empty());
                return draft.is_some_and(|d| d.git_note);
            }
        }
    };
    assert!(asked(&mut app, &mut wire));
    open_seal(&mut app, &mut wire, committed);
    assert!(!asked(&mut app, &mut wire), "the next Seal is asked again");
}

/// Its Seal stands; the Eval's page says the note was not added, and why,
/// until the person puts it away. Nothing is sent again.
#[test]
fn a_git_note_not_added_is_said_on_the_evals_page_once() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.places.open(ActiveSheet::EvalView {
        project: weft(),
        eval: "evl_3".into(),
        at: Vec::new(),
    });
    let committed =
        json!({"questions": [], "git": {"commit": "3f2a91c0d4", "repo": "weft"}, "eval": "evl_3"});
    open_seal(&mut app, &mut wire, committed);
    app.dispatch(BarAct::SealNote);
    app.dispatch(confirm("accepted", None));
    let sealing = |(_, c): &(u64, Call)| matches!(c, Call::Act { act, .. } if act == "seal");
    let (id, _) = wire.calls().into_iter().find(sealing).expect("sealed");
    let note = json!({"commit": "3f2a91c0d4", "repo": "weft", "failed": "fatal: File exists."});
    wire.answer(id, json!({"receipt": {}, "note": note}));
    pumped(&mut app, |a| a.acts.note_failed.is_some());
    let line = app.render().find_layer("note failed").expect("said on its page").clone();
    let said = line.all_text();
    assert!(said.contains("was not added to 3f2a91c in weft"), "{said}");
    assert!(said.contains("fatal: File exists. Your Seal is recorded."), "{said}");
    app.dispatch(line.find_layer("btn Close note failed").unwrap().action.clone().unwrap());
    assert!(app.render().find_layer("note failed").is_none());
    assert!(seals(&mut wire).is_empty(), "nothing is sealed again");
}
