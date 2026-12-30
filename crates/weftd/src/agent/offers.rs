//! What a harness offers to run on, asked of the harness itself: no model is
//! called. One that tells them only in a session is given an empty one, which is
//! deleted after.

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
    let (opened, on) = first(&events);
    let models = session.able();
    drop(session);
    if let (Some(id), Some(Lists::InSession { forget })) = (opened, &h.headless.lists) {
        prints(h, &h.argv(&[&forget[..], &[id]].concat()), folder);
    }
    let on = on?;
    Some(Offers { model: on.model, effort: on.effort, models: models? })
}

/// The session it opened to tell, where it did, and what a new one runs on.
fn first(events: &Receiver<Event>) -> (Option<String>, Option<Models>) {
    let mut opened = None;
    let until = Instant::now() + WITHIN;
    loop {
        match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Event::Models(models)) => return (opened, Some(models)),
            Ok(Event::Session(id)) => opened = Some(id),
            Err(_) | Ok(Event::Refused(_) | Event::SignedOut | Event::Gone(_)) => {
                return (opened, None);
            }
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
            None => {
                table["args"] = json!([dir.path().join("agent.sh")]);
                table["headless"]["command"] = json!([]);
            }
        }
        let h = Harness::of("stand-in", &table).unwrap();
        let got = offers(&h, dir.path(), "offers", &dir.path().join("agents"));
        (got, std::fs::read_to_string(dir.path().join("asked")).unwrap_or_default())
    }

    #[test]
    fn a_session_opened_to_list_the_models_is_deleted_after() {
        let first = r#"{"id":1,"result":{"_meta":{"defaultAuthMethodId":"key","modelState":{"currentModelId":"default","availableModels":[{"modelId":"default","name":"Auto"}]}}}}"#;
        let opened = r#"{"id":2,"result":{"sessionId":"5e551011","configOptions":[{"id":"model","category":"model","currentValue":"big","options":[{"value":"big","name":"Big 2"}]}]}}"#;
        let script = |first: &str| {
            format!(
                "[ $# = 0 ] || {{ echo \"$*\" >> asked; exit; }}\nread -r _; echo '{first}'; read -r line || exit; echo \"$line\" >> asked; echo '{opened}'; read -r _"
            )
        };
        let (got, asked) = said("grok", &script(first));
        let big = Model { id: "big".into(), name: "Big 2".into(), efforts: Vec::new() };
        assert_eq!(got, Some(Offers { model: "big".into(), effort: None, models: vec![big] }));
        let asked: Vec<&str> = asked.lines().collect();
        assert!(asked[0].contains("session/new"), "{asked:?}");
        assert_eq!(asked[1..], ["sessions delete 5e551011"]);
        let (got, asked) = said("grok", &script(&first.replace("\"key\"", "null")));
        assert_eq!((got, &asked[..]), (None, ""), "signed out: no session");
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
