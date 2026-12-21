//! What a harness offers to run on, asked of the harness itself: a session
//! that is sent no prompt, so no model is called.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use weft_core::models::{Model, Offers};

use super::{Event, Models, Pick, Session, Start};
use crate::harness::Harness;

/// How long a harness has to start and say what it runs on.
const STARTS: Duration = Duration::from_secs(60);
/// How long after that it may still move to the person's own model.
const SETTLES: Duration = Duration::from_secs(1);
/// How long a change of model takes at most.
const CHANGES: Duration = Duration::from_secs(10);

/// It is signed out, or gone: what it offers cannot be told.
struct CannotTell;

/// `folder` is Weft's own and empty; `mark` and `kept` are as for any session.
pub fn offers(h: &Harness, folder: &Path, mark: &str, kept: &Path) -> Option<Offers> {
    let start = Start { folder: folder.into(), resume: None, env: Vec::new(), words: Vec::new() };
    let (session, events) = Session::start(h, start, mark, kept).ok()?;
    ask(&session, &events).ok().flatten()
}

fn ask(session: &Session, events: &Receiver<Event>) -> Result<Option<Offers>, CannotTell> {
    let Some(mut on) = next(events, STARTS)? else { return Ok(None) };
    while let Some(later) = next(events, SETTLES)? {
        on = later;
    }
    let models = match session.able() {
        Some(models) => models,
        None => one_by_one(session, events, &on)?,
    };
    Ok(Some(Offers { model: on.model, effort: on.effort, models }))
}

/// For a harness that tells only the efforts of the model it is on: each
/// model is picked in turn, for this session alone.
fn one_by_one(
    session: &Session,
    events: &Receiver<Event>,
    on: &Models,
) -> Result<Vec<Model>, CannotTell> {
    let mut models = Vec::new();
    for m in &on.models {
        let efforts = if m.id == on.model {
            on.efforts.clone()
        } else {
            session.pick(&Pick::Model(m.id.clone()));
            let now = next(events, CHANGES)?.filter(|now| now.model == m.id);
            now.map(|now| now.efforts).unwrap_or_default()
        };
        models.push(Model { id: m.id.clone(), name: m.name.clone(), efforts });
    }
    Ok(models)
}

/// What it says next of its models; None when it says nothing in time, or
/// refuses the change.
fn next(events: &Receiver<Event>, within: Duration) -> Result<Option<Models>, CannotTell> {
    let until = Instant::now() + within;
    while let Ok(event) = events.recv_timeout(until.saturating_duration_since(Instant::now())) {
        match event {
            Event::Models(models) => return Ok(Some(models)),
            Event::Refused(_) => return Ok(None),
            Event::SignedOut | Event::Gone(_) => return Err(CannotTell),
            _ => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A stand-in that speaks ACP: two models, whose efforts it tells only
    /// for the one it is on.
    fn stand_in(dir: &Path, opens: &str) -> Harness {
        let script = r#"on() {
  case $1 in small) levels='{"value":"low","name":"Low"}';; *) levels='{"value":"low","name":"Low"},{"value":"max","name":"Max"}';; esac
  printf '"configOptions":[{"id":"m","category":"model","currentValue":"%s","options":[{"value":"big","name":"Big 2"},{"value":"small","name":"Small 1"}]},{"id":"e","category":"thought_level","currentValue":"low","options":[%s]}]' "$1" "$levels"
}
read -r _; echo '{"id":1,"result":{}}'
read -r _; OPENS
while read -r line; do
  echo "$line" >> asked
  case $line in *'"value":"small"'*) echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"config_option_update\",$(on small)}}}";; esac
done"#
            .replace("OPENS", opens);
        std::fs::write(dir.join("agent.sh"), script).unwrap();
        let mut table = weft_core::harness::fixture::file("grok");
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.join("agent.sh")]);
        table["headless"]["command"] = json!([]);
        Harness::of("stand-in", &table).unwrap()
    }

    fn said(opens: &str) -> (Option<Offers>, String) {
        let dir = tempfile::tempdir().unwrap();
        let h = stand_in(dir.path(), opens);
        let got = offers(&h, dir.path(), "offers", &dir.path().join("agents"));
        (got, std::fs::read_to_string(dir.path().join("asked")).unwrap_or_default())
    }

    #[test]
    fn each_model_is_told_with_its_own_efforts_and_no_prompt_is_sent() {
        let (got, asked) = said(r#"echo "{\"id\":2,\"result\":{\"sessionId\":\"s1\",$(on big)}}""#);
        let named =
            |id: &str, name: &str| weft_core::session::Named { id: id.into(), name: name.into() };
        let (low, max) = (named("low", "Low"), named("max", "Max"));
        let big = Model { id: "big".into(), name: "Big 2".into(), efforts: vec![low.clone(), max] };
        let small = Model { id: "small".into(), name: "Small 1".into(), efforts: vec![low] };
        let on =
            Offers { model: "big".into(), effort: Some("low".into()), models: vec![big, small] };
        assert_eq!(got, Some(on));
        assert!(!asked.contains("session/prompt"), "{asked}");
    }

    #[test]
    fn a_harness_that_is_signed_out_tells_nothing() {
        let out = r#"echo '{"id":2,"error":{"code":-32000,"message":"Authentication required"}}'"#;
        assert_eq!(said(out).0, None);
    }
}
