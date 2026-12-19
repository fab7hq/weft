//! Reviews of a unit of work: an Eval of one session or one team item, and
//! the Seal on it. Each is bound to the unit's id and its revision, so two
//! units' Evals never touch one another. The Eval's tasks, citations and
//! report are the ones an Ask's Eval has.

use serde_json::{Value, json};

use crate::evaluate::{EvalError, str_of};
use crate::store;
use crate::unit::{self, Last, Unit};
use crate::workspace::Workspace;

/// The unit's last completed Eval that no one withdrew.
fn last_completed(ws: &Workspace, key: &str) -> Result<Option<Last>, EvalError> {
    let events = store::events(ws)?;
    let voided = |id: &str| events.iter().any(|e| e["type"] == "eval.voided" && e["id"] == id);
    let last = events
        .iter()
        .rev()
        .filter(|e| e["type"] == "eval.completed" && e["data"]["basis"]["unit"] == key)
        .map(|e| str_of(e, "id"))
        .find(|id| !voided(id));
    last.map(|id| {
        let brief = crate::evaluate::load_brief(ws, &id)?;
        Ok(Last { eval_id: id, unit: brief["unit"].clone() })
    })
    .transpose()
}

/// The unit as an Eval opened now would read it. Nothing is written.
pub(crate) fn status(ws: &Workspace, unit: &Unit) -> Result<Value, EvalError> {
    unit.named()?;
    let last = last_completed(ws, &unit.key())?;
    let read = unit::read(ws, unit, last.as_ref())?.unit;
    Ok(json!({
        "unit": read["key"], "revision": read["revision"], "start": read["start"],
        "cutoff": read["cutoff"], "files": read["files"], "unattributed": read["unattributed"],
        "gaps": read["gaps"],
    }))
}
