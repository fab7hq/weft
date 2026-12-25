//! What a harness offers to run on, asked of the harness itself with no
//! session opened: nothing of it is kept there, and no model is called.

use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use weft_core::headless::Lists;
use weft_core::models::{Model, Offers};

use super::account::{command, end_late};
use super::session::own_model;
use super::{Event, Models, Named, Session, Start};
use crate::harness::Harness;

/// How long a harness has to start and say what it runs on.
const WITHIN: Duration = Duration::from_secs(60);

/// `folder` is Weft's own and empty; `mark` and `kept` are as for any session.
/// None when it cannot tell, as while the person is signed out.
pub fn offers(h: &Harness, folder: &Path, mark: &str, kept: &Path) -> Option<Offers> {
    if let Some(Lists::Printed { command, efforts }) = &h.headless.lists {
        return printed(&prints(h, command, folder)?, own_model(h).as_deref(), efforts);
    }
    let start = Start {
        folder: folder.into(),
        resume: None,
        env: Vec::new(),
        words: Vec::new(),
        only_lists: true,
    };
    let (session, events) = Session::start(h, start, mark, kept).ok()?;
    let _waited = crate::process::waits_for(session.leader());
    let on = first(&events)?;
    Some(Offers { model: on.model, effort: on.effort, models: session.able()? })
}

fn first(events: &Receiver<Event>) -> Option<Models> {
    let until = Instant::now() + WITHIN;
    loop {
        match events.recv_timeout(until.saturating_duration_since(Instant::now())).ok()? {
            Event::Models(models) => return Some(models),
            Event::Refused(_) | Event::SignedOut | Event::Gone(_) => return None,
            _ => {}
        }
    }
}

fn prints(h: &Harness, args: &[String], folder: &Path) -> Option<String> {
    let mut command = command(h, args.iter());
    let asked = command.current_dir(folder).stdout(Stdio::piped()).spawn().ok()?;
    let late = end_late(asked.id());
    let said = asked.wait_with_output().ok()?;
    drop(late);
    said.status.success().then(|| String::from_utf8_lossy(&said.stdout).into_owned())
}

/// The models of `lines`, each with those of `efforts` it has; `own` is the name of the person's, at its effort.
fn printed(lines: &str, own: Option<&str>, efforts: &[String]) -> Option<Offers> {
    let mut on = Offers::default();
    let columns = |l: &'_ str| -> Option<(String, String)> {
        let (id, name) = l.split_once('\t').or_else(|| l.split_once("  "))?;
        Some((id.trim().into(), name.trim().into()))
    };
    for (id, name) in lines.lines().filter_map(columns) {
        let (id, called, effort) = at_effort(&id, &name, efforts);
        if own == Some(&name[..]) {
            (on.model, on.effort) = (id.into(), effort.as_ref().map(|e| e.id.clone()));
        }
        let at = on.models.iter().position(|m| m.id == id).unwrap_or_else(|| {
            on.models.push(Model { id: id.into(), name: called.into(), efforts: Vec::new() });
            on.models.len() - 1
        });
        on.models[at].efforts.extend(effort);
    }
    let place = |e: &Named| efforts.iter().position(|o| *o == e.id);
    on.models.iter_mut().for_each(|m| m.efforts.sort_by_key(place));
    (!on.models.is_empty()).then_some(on)
}

/// `two-high` and `Two (High)` are `two`, `Two` at `high`.
fn at_effort<'a>(
    id: &'a str,
    name: &'a str,
    efforts: &[String],
) -> (&'a str, &'a str, Option<Named>) {
    let split = || {
        let (called, level) = name.strip_suffix(')')?.rsplit_once(" (")?;
        let effort = level.to_lowercase();
        efforts.contains(&effort).then_some(())?;
        let id = id.strip_suffix(&effort)?.strip_suffix('-')?;
        Some((id, called, Some(Named { id: effort, name: level.into() })))
    };
    split().unwrap_or((id, name, None))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LISTED: &str = r#"{"id":1,"result":{"_meta":{"defaultAuthMethodId":AUTH,"modelState":{"currentModelId":"big","availableModels":[{"modelId":"big","name":"Big 2","_meta":{"reasoningEffort":"low","reasoningEfforts":[{"value":"low","label":"Low"},{"value":"max","label":"Max"}]}},{"modelId":"small","name":"Small 1"}]}}}}"#;

    fn named(id: &str, name: &str) -> Named {
        Named { id: id.into(), name: name.into() }
    }

    /// What `harness` offers, its program a script; and what it was sent.
    fn said(harness: &str, script: &str) -> (Option<Offers>, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("agent.sh"), script).unwrap();
        let mut table = weft_core::harness::fixture::file(harness);
        table["program"] = json!("/bin/sh");
        match table["headless"]["lists"].get_mut("command") {
            Some(words) => *words = json!([dir.path().join("agent.sh"), words[0]]),
            None => table["headless"]["command"] = json!([dir.path().join("agent.sh")]),
        }
        let h = Harness::of("stand-in", &table).unwrap();
        let got = offers(&h, dir.path(), "offers", &dir.path().join("agents"));
        (got, std::fs::read_to_string(dir.path().join("asked")).unwrap_or_default())
    }

    #[test]
    fn a_first_answer_that_lists_the_models_is_all_that_is_asked_for() {
        let answers = |auth: &str| {
            let listed = LISTED.replace("AUTH", auth);
            format!("while read -r line; do echo \"$line\" >> asked; echo '{listed}'; done")
        };
        let (got, asked) = said("grok", &answers("\"key\""));
        let efforts = vec![named("low", "Low"), named("max", "Max")];
        let big = Model { id: "big".into(), name: "Big 2".into(), efforts };
        let small = Model { id: "small".into(), name: "Small 1".into(), efforts: Vec::new() };
        let on =
            Offers { model: "big".into(), effort: Some("low".into()), models: vec![big, small] };
        assert_eq!(got, Some(on));
        assert_eq!(asked.lines().count(), 1, "no session: {asked}");
        assert_eq!(said("grok", &answers("null")).0, None, "signed out");
    }

    #[test]
    fn printed_models_are_read_and_a_failure_tells_nothing() {
        let script = |code: u8| {
            format!(
                "[ \"$1\" = models ] && printf 'Fetching...\\ntwo-high\\tTwo (High)\\n'; exit {code}"
            )
        };
        let models = said("antigravity", &script(0)).0.expect("its models").models;
        let two =
            Model { id: "two".into(), name: "Two".into(), efforts: vec![named("high", "High")] };
        assert_eq!(models, [two]);
        assert_eq!(said("antigravity", &script(1)).0, None);
    }

    #[test]
    fn a_printed_model_has_its_efforts_from_the_lowest_and_the_persons_is_known() {
        let lines = "a-high\tA (High)\na-xhigh  A (XHigh)\na-low\tA (Low)\nb-neon\tB (Neon)\n";
        let order = ["low", "medium", "high", "xhigh"].map(String::from);
        let on = printed(lines, Some("A (Low)"), &order).unwrap();
        assert_eq!((on.model.as_str(), on.effort.as_deref()), ("a", Some("low")));
        let a = [named("low", "Low"), named("high", "High"), named("xhigh", "XHigh")];
        assert_eq!(on.efforts("a"), Some(&a[..]));
        assert_eq!(
            on.models[1],
            Model { id: "b-neon".into(), name: "B (Neon)".into(), efforts: Vec::new() }
        );
        assert_eq!(printed(lines, None, &order).unwrap().model, "", "not said");
        assert_eq!(printed("Please sign in\n", None, &order), None);
    }
}
