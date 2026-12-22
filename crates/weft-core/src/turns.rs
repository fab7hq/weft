//! An agent's state, as its harness's hooks reported it.
//!
//! Each hook runs `weft signal`, and weftd records what its harness file's
//! `[signal]` says the hook means: four events about the turn and one about
//! the session, the same for every harness, one line per change in Weft's own
//! receipts, `~/.fab7/weft/sessions/<project key>/<harness>/<id>.jsonl`
//! (turn-state.md). Weft reads nothing off the screen:
//! a state is a recorded report or it is none.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ledger::Unit;

/// The five events. Which hook stands for each is the harness file's to
/// say; Weft's code never knows a hook's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// A session started and is at its input.
    Ready,
    /// A turn started.
    Working,
    /// The harness is asking its person something.
    Waiting,
    /// The turn ended. Never "done": that is an Eval and a Seal.
    TurnEnded,
    /// The session ended: its harness said so.
    Ended,
}

impl Turn {
    /// The turn as every client says it.
    pub fn words(self) -> &'static str {
        crate::words::word(match self {
            Turn::Ready => "turn.ready",
            Turn::Working => "turn.working",
            Turn::Waiting => "turn.waiting",
            Turn::TurnEnded | Turn::Ended => "turn.turn_ended",
        })
    }
}

impl Turn {
    pub fn recorded(text: &str) -> Option<Self> {
        match text {
            "ready" => Some(Turn::Ready),
            "working" => Some(Turn::Working),
            "waiting" => Some(Turn::Waiting),
            "turn_ended" => Some(Turn::TurnEnded),
            "ended" => Some(Turn::Ended),
            _ => None,
        }
    }

    /// What the list says.
    pub fn plain(self) -> &'static str {
        match self {
            Turn::Ready => "ready",
            Turn::Working => "working",
            Turn::Waiting => "needs you",
            Turn::TurnEnded => "turn ended",
            Turn::Ended => "ended",
        }
    }
}

/// One session's receipts: when it was first heard of, and its latest event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub harness: String,
    pub id: String,
    /// The first event's time, in milliseconds since the epoch.
    pub first: i64,
    pub latest: Turn,
    /// The latest event's time, in milliseconds since the epoch.
    pub at: i64,
    /// The turn ended on an error, by its harness's own word.
    pub failed: bool,
    /// Something was said in it: it did more than start and end.
    pub used: bool,
}

/// One `turns.jsonl`, read tolerantly: a line that is torn, unreadable, or
/// names an event that is not one of the four is skipped. No event, no
/// session.
pub fn read(harness: &str, id: &str, text: &str) -> Option<Session> {
    let mut out: Option<Session> = None;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(turn) = v.get("event").and_then(Value::as_str).and_then(Turn::recorded) else {
            continue;
        };
        let Some(at) = v.get("time").and_then(Value::as_str).and_then(millis) else { continue };
        // A question asked without stopping the turn, still unanswered: the
        // harness is asking its person, whatever its turn is doing.
        let asking = v.get("asking") == Some(&Value::Bool(true));
        let turn = if asking && turn != Turn::Ended { Turn::Waiting } else { turn };
        let failed = turn == Turn::TurnEnded && v.get("failed") == Some(&Value::Bool(true));
        let used = !matches!(turn, Turn::Ready | Turn::Ended);
        match &mut out {
            None => {
                out = Some(Session {
                    harness: harness.into(),
                    id: id.into(),
                    first: at,
                    latest: turn,
                    at,
                    failed,
                    used,
                })
            }
            Some(s) => {
                s.first = s.first.min(at);
                s.used |= used;
                if at >= s.at {
                    s.latest = turn;
                    s.at = at;
                    s.failed = failed;
                }
            }
        }
    }
    out
}

/// Whether an agent in this state is asking its person for input: a
/// question, a choice, a permission. This is NEEDS YOU, and nothing else is:
/// work waiting on its next step is the person's to pick up when they
/// choose, and a finished turn says nothing about whether the work is done.
pub fn is_asking(state: Option<Turn>) -> bool {
    state == Some(Turn::Waiting)
}

/// Why Weft will not type into an agent on its own, as `words` keys. The
/// person may still say to type anyway.
pub const WORKING: &str = "not_ready.working";
pub const ASKING: &str = "not_ready.asking";
pub const UNKNOWN: &str = "not_ready.unknown";

/// May Weft type into an agent in this state? Only after `ready` or
/// `turn_ended`: Weft recognises ready rather than every way of being
/// unready, so no event at all is a refusal too.
pub fn may_type(state: Option<Turn>) -> Result<(), &'static str> {
    match state {
        Some(Turn::Ready | Turn::TurnEnded) => Ok(()),
        Some(Turn::Working) => Err(crate::words::word(WORKING)),
        Some(Turn::Waiting) => Err(crate::words::word(ASKING)),
        Some(Turn::Ended) | None => Err(crate::words::word(UNKNOWN)),
    }
}

/// The turn of a unit's session in a project's session index.
pub fn turn_in(unit: &Unit, index: &[crate::sessions::Row]) -> Option<Turn> {
    let (harness, id) = match &unit.arrived {
        Some(a) => (a.host.as_str(), a.session.as_str()),
        None => (unit.harness.as_str(), unit.session_ref.as_deref()?),
    };
    index.iter().find(|r| r.harness == harness && r.id == id)?.turn
}

/// How an agent came to run its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Weft started it to resume it.
    Resumed,
    /// A signal from inside it, carrying its token, named it.
    Signalled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    pub session: String,
    pub how: How,
}

/// A pane, as Weft's pane map keeps it: what it was started as, and the
/// session it runs once Weft has bound one to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    pub pane: u32,
    pub harness: String,
    /// When Weft started it, in milliseconds since the epoch.
    pub at: i64,
    pub session: Option<Bound>,
    #[serde(skip)]
    pub running: bool,
}

impl Started {
    /// A pane Weft has just started, to resume `resumed` when it names a
    /// session: that one is known at start, so no command line is read.
    pub fn new(pane: u32, harness: &str, at: i64, resumed: Option<String>) -> Self {
        Started {
            pane,
            harness: harness.into(),
            at,
            session: resumed.map(|session| Bound { session, how: How::Resumed }),
            running: true,
        }
    }
}

/// A time in the shape every receipt carries: `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn stamp(millis: i64) -> String {
    // Howard Hinnant's civil-from-days.
    let (days, rem) = (millis.div_euclid(86_400_000), millis.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, sec, ms) = (rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{sec:02}.{ms:03}Z")
}

/// Milliseconds since the epoch from the shape RingFrame writes:
/// `YYYY-MM-DDTHH:MM:SS[.mmm]Z`. Anything else is not a time Weft reads.
pub fn millis(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || !text.ends_with('Z') {
        return None;
    }
    let num = |a: usize, z: usize| text.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let frac = match text[19..text.len() - 1].strip_prefix('.') {
        Some(f) => format!("{f:0<3}").get(..3)?.parse::<i64>().ok()?,
        None if text.len() == 20 => 0,
        None => return None,
    };
    // Howard Hinnant's days-from-civil.
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + h * 3600 + mi * 60 + s) * 1000 + frac)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_turn_is_said_in_the_words_every_client_shows() {
        assert_eq!(Turn::Waiting.words(), "needs you");
        assert_eq!(Turn::Working.words(), "working");
        assert_eq!(Turn::Ended.words(), Turn::TurnEnded.words());
    }

    use super::*;
    use serde_json::json;

    const T0: &str = "2026-09-27T10:00:00.000Z";

    fn line(event: &str, session: &str, time: &str) -> String {
        format!("{}\n", json!({"event": event, "session_id": session, "time": time}))
    }

    #[test]
    fn the_latest_event_is_the_state_and_a_line_that_is_not_one_is_skipped() {
        let text = [
            line("ready", "s1", "2026-09-27T10:00:00.000Z"),
            line("working", "s1", "2026-09-27T10:00:05.000Z"),
            "{torn".to_string(),
            line("done", "s1", "2026-09-27T10:00:09.000Z"),
            line("turn_ended", "s1", "2026-09-27T10:00:07.000Z"),
        ]
        .concat();
        let s = read("claude-code", "s1", &text).expect("a session");
        assert_eq!(s.latest, Turn::TurnEnded);
        assert_eq!(s.first, millis("2026-09-27T10:00:00.000Z").unwrap());
        assert_eq!(read("claude-code", "s1", "{torn\n"), None, "no event, no session");
    }

    /// §6 test 3: with no receipts, Weft does not type on its own.
    #[test]
    fn with_no_receipts_nothing_may_be_typed() {
        assert_eq!(may_type(None), Err(crate::words::word(UNKNOWN)));
    }

    /// §6 test 4: Weft types on its own after `ready` and `turn_ended`, and
    /// after nothing else; each refusal names its reason.
    #[test]
    fn weft_types_on_its_own_only_after_ready_or_a_turn_that_ended() {
        assert_eq!(may_type(Some(Turn::Ready)), Ok(()));
        assert_eq!(may_type(Some(Turn::TurnEnded)), Ok(()));
        assert_eq!(may_type(Some(Turn::Working)), Err("the agent is working"));
        assert_eq!(may_type(Some(Turn::Waiting)), Err("the agent is asking you something"));
        assert_eq!(may_type(None), Err("Weft can't tell whether the agent is ready"));
    }

    #[test]
    fn a_session_that_ended_is_its_fifth_event() {
        assert_eq!(Turn::recorded("ended"), Some(Turn::Ended));
        let text =
            [line("working", "s1", T0), line("ended", "s1", "2026-09-27T10:00:09.000Z")].concat();
        assert_eq!(read("claude-code", "s1", &text).unwrap().latest, Turn::Ended);
        assert!(may_type(Some(Turn::Ended)).is_err(), "nothing to type into");
        assert!(!is_asking(Some(Turn::Ended)));
    }

    #[test]
    fn needs_you_is_an_agent_asking() {
        assert!(is_asking(Some(Turn::Waiting)));
        for other in [None, Some(Turn::Ready), Some(Turn::Working), Some(Turn::TurnEnded)] {
            assert!(!is_asking(other), "{other:?}");
        }
    }

    /// Weft 0.8 wrote `asked` for a turn whose reply ended in a question.
    #[test]
    fn an_older_receipt_of_a_reply_that_asked_is_a_turn_that_ended() {
        let old = r#"{"event":"turn_ended","session":"s1","time":"2026-09-27T10:00:00.000Z","asked":true}"#;
        let read = read("claude-code", "s1", old).unwrap();
        assert_eq!(read.latest, Turn::TurnEnded);
        assert!(!is_asking(Some(read.latest)) && may_type(Some(read.latest)).is_ok());
    }

    #[test]
    fn a_stamp_reads_back_as_the_instant_it_names() {
        for ms in [0, 1_767_225_600_007, 1_709_164_800_000, 4_102_444_800_999] {
            assert_eq!(millis(&stamp(ms)), Some(ms), "{}", stamp(ms));
        }
    }

    #[test]
    fn a_recorded_time_reads_as_the_instant_it_named() {
        assert_eq!(millis("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(millis("2026-01-01T00:00:00.007Z"), Some(1_767_225_600_007));
        assert_eq!(millis("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        assert_eq!(millis("2026-01-01T00:00:00+01:00"), None, "not RingFrame's shape");
        assert_eq!(millis("nonsense"), None);
    }
}
