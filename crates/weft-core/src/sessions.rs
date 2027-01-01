//! The harness sessions Weft has a receipt for, in a project.
//!
//! A harness owns its own session and can open one again by id. Weft keeps
//! only the id, the events its hooks signalled and the harness process, in
//! its own receipts: `~/.fab7/weft/sessions/<project key>/
//! <harness>/<id>.jsonl`. A session with no receipt is a session Weft cannot
//! name, and it says so rather than guessing.

/// A project's key: the first 12 hex digits of the SHA-256 of its path.
pub fn project_key(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let s = path.to_string_lossy();
    let trimmed = if s.len() > 1 { s.trim_end_matches('/') } else { &s };
    let digest = Sha256::digest(trimmed.as_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Whether a session id is only an id: letters, digits, `.`, `_` and `-`,
/// not starting with `-`. The ids come from a project's files (a receipt
/// directory's name, a ledger's `session_ref`), which a cloned repository can
/// write; anything else could become words of its own on the resume command
/// line, a flag among them.
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// When a session was last used, from its turn receipts and its last
/// prompt's time: `None` when it never held a conversation (it only started
/// and ended), so there is nothing to resume.
pub fn last_used(turns: Option<&crate::turns::Session>, prompted: Option<i64>) -> Option<i64> {
    prompted.max(turns.filter(|t| t.used).map(|t| t.at))
}

/// A time reads as its hour and minute, as the receipts count them (UTC).
/// The date is not shown: a session you would reopen is one you remember
/// starting.
pub fn clock(at: i64) -> String {
    let minutes = at.div_euclid(60_000).rem_euclid(24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

// --- The session index (sessions.md "The session index") -----------------

use serde::{Deserialize, Serialize};

use crate::ledger::Unit;
use crate::turns::{Started, Turn};

/// The harness process a session's receipts name: its pid,
/// and when it started, in the kernel's own units. A pid with another start
/// time is another process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    pub start: String,
}

/// The process a session's newest readable receipt names, if any. A resumed
/// session's new process is written on a line of its own; a line with none
/// (a hook under the harness's shared server) means no process
/// holds it now.
pub fn process(text: &str) -> Option<Process> {
    let v: serde_json::Value =
        text.lines().rev().find_map(|line| serde_json::from_str(line).ok())?;
    let pid = u32::try_from(v.get("pid")?.as_u64()?).ok()?;
    Some(Process { pid, start: v.get("pid_start")?.as_str()?.to_string() })
}

/// One session, as Weft's receipts for it read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub session: crate::turns::Session,
    pub process: Option<Process>,
    /// Its harness's own stream, open now, has spoken of it.
    pub streamed: bool,
}

/// Whether a session runs: a fact read from the machine, never a guess from
/// how long it has been quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Ended,
    /// Neither can be known: no process and no end on record. Read as
    /// "last active 11:25".
    Quiet,
}

/// One session of a project, as weftd keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub harness: String,
    /// Its account, when its app has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<crate::accounts::Named>,
    pub state: State,
    /// Its latest turn event; none when it has no turn receipt, or ended.
    #[serde(default)]
    pub turn: Option<Turn>,
    /// When it was first heard of, in milliseconds since the epoch.
    pub started: i64,
    /// When it was last used, else `started`.
    pub last: i64,
    /// The title of the latest Ask made in it.
    #[serde(default)]
    pub title: Option<String>,
    /// The line its title was cut from, when it was cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
    /// How many Asks were made in it.
    pub asks: usize,
    /// The Weft pane that holds it, running or ended, until that is closed.
    #[serde(default)]
    pub pane: Option<u32>,
    /// It held a conversation, so there is something to resume.
    pub resumable: bool,
}

impl Row {
    /// A row with only its harness, id, state, turn and time: the rest none.
    pub fn of(harness: &str, id: &str, state: State, turn: Option<Turn>, at: i64) -> Self {
        Row {
            id: id.into(),
            harness: harness.into(),
            account: None,
            state,
            turn,
            started: at,
            last: at,
            title: None,
            whole: None,
            asks: 0,
            pane: None,
            resumable: true,
        }
    }
}

/// Every session of a project: each one Weft's receipts name that runs or in
/// which something was said, and each pane's own, named yet or not. `alive` says whether a recorded harness process still
/// runs with its recorded start time. Running first, then the rest, each
/// newest first.
pub fn index(
    heard: &[Heard],
    panes: &[Started],
    units: &[Unit],
    alive: &dyn Fn(&Process) -> bool,
) -> Vec<Row> {
    let named = |harness: &str, id: &str| is_id(harness) && is_id(id);
    let mut newest_for_proc: std::collections::HashMap<(u32, &str), i64> = Default::default();
    for h in heard.iter().filter(|h| named(&h.session.harness, &h.session.id)) {
        if let Some(p) = &h.process {
            let entry = newest_for_proc.entry((p.pid, p.start.as_str())).or_insert(h.session.at);
            if h.session.at > *entry {
                *entry = h.session.at;
            }
        }
    }
    let mut rows: Vec<Row> = Vec::new();
    for h in heard.iter().filter(|h| named(&h.session.harness, &h.session.id)) {
        let s = &h.session;
        let state = if s.latest == Turn::Ended {
            State::Ended
        } else {
            match &h.process {
                Some(p)
                    if alive(p)
                        && newest_for_proc.get(&(p.pid, p.start.as_str())) == Some(&s.at) =>
                {
                    State::Running
                }
                Some(_) => State::Ended,
                // Its harness's stream says a turn runs.
                None if h.streamed && matches!(s.latest, Turn::Working | Turn::Waiting) => {
                    State::Running
                }
                None => State::Quiet,
            }
        };
        let used = last_used(Some(s), None);
        rows.push(Row {
            id: s.id.clone(),
            harness: s.harness.clone(),
            account: None,
            state,
            turn: Some(s.latest).filter(|t| *t != Turn::Ended),
            started: s.first,
            last: used.unwrap_or(s.first),
            title: None,
            whole: None,
            asks: 0,
            pane: None,
            resumable: used.is_some(),
        });
    }
    // A Weft pane bound to a session is a fact about it: running while the
    // pane runs, ended once the pane's harness has exited.
    for p in panes.iter().filter(|p| is_id(&p.harness)) {
        // Until its harness names its session, a pane's row has no id.
        let bound = p.session.as_ref().map(|b| b.session.as_str()).filter(|id| is_id(id));
        let at =
            bound.and_then(|id| rows.iter().position(|r| r.harness == p.harness && r.id == id));
        let row = match at {
            Some(i) => &mut rows[i],
            None => {
                let mut row = Row::of(&p.harness, bound.unwrap_or(""), State::Quiet, None, p.at);
                row.resumable = false;
                rows.push(row);
                rows.last_mut().expect("just pushed")
            }
        };
        if p.running {
            (row.state, row.pane) = (State::Running, Some(p.pane));
        } else if row.pane.is_none() && row.state != State::Running {
            (row.state, row.pane) = (State::Ended, Some(p.pane));
        }
    }
    // The Asks made in each session: one pass over the board, however
    // many sessions and Asks a project collects.
    let mut made: std::collections::HashMap<&str, (usize, &Unit)> = Default::default();
    for u in units {
        let Some(id) = u.session_ref.as_deref() else { continue };
        let e = made.entry(id).or_insert((0, u));
        e.0 += 1;
        if u.asked_at >= e.1.asked_at {
            e.1 = u;
        }
    }
    for row in &mut rows {
        if let Some((n, latest)) = made.get(row.id.as_str()) {
            (row.asks, row.title) = (*n, Some(latest.title.clone()));
        }
    }
    // An app starts a session each time it starts: one in which nothing was
    // said has nothing to read and nothing to go on with.
    rows.retain(|r| r.state == State::Running || r.pane.is_some() || r.resumable || r.asks > 0);
    rows.sort_by(order);
    rows
}

/// The index's order: running first, then the rest, each newest first.
pub fn order(a: &Row, b: &Row) -> std::cmp::Ordering {
    (b.state == State::Running)
        .cmp(&(a.state == State::Running))
        .then(b.last.cmp(&a.last))
        .then(a.id.cmp(&b.id))
        .then(a.harness.cmp(&b.harness))
        .then(a.pane.cmp(&b.pane))
}

impl Row {
    /// Its app, and its account when that has several.
    pub fn called(&self) -> String {
        crate::accounts::called(&self.harness, self.account.as_ref())
    }

    /// What names this row from one list to the next: its harness and
    /// session, or, for a pane whose session is not named yet, its pane.
    pub fn key(&self) -> String {
        match (self.id.is_empty(), self.pane) {
            (true, Some(pane)) => format!("{}/pane {pane}", self.harness),
            _ => format!("{}/{}", self.harness, self.id),
        }
    }
}

/// How many of the newest ended sessions a project's list carries as they
/// are, whatever day they were used. Thousands of sessions keep the list
/// small: the older ones are listed a page at a time as earlier sessions.
pub const LATEST_ENDED: usize = 7;

/// How many earlier sessions one page lists.
pub const PAGE: usize = 50;

/// The rows a project's list carries as they are, from `rows` in the
/// index's order: every running one and every one a pane holds, then the
/// newest [`LATEST_ENDED`] of the rest. Every other row is earlier, listed a
/// page at a time.
pub fn carried(rows: &[Row]) -> Vec<Row> {
    let mut ended = 0;
    rows.iter()
        .filter(|r| {
            if r.state == State::Running || r.pane.is_some() {
                return true;
            }
            if ended == LATEST_ENDED {
                return false;
            }
            ended += 1;
            true
        })
        .cloned()
        .collect()
}

/// A client's rows after an `agents` event: the rows `gone` names taken
/// out, `changed` put in place of the rows they name or added, in the
/// index's order.
pub fn apply(rows: &mut Vec<Row>, changed: &[Row], gone: &[String]) {
    let moved: std::collections::HashSet<String> =
        gone.iter().cloned().chain(changed.iter().map(Row::key)).collect();
    rows.retain(|r| !moved.contains(&r.key()));
    rows.extend(changed.iter().cloned());
    rows.sort_by(order);
}

/// Rows no Ask has titled take their session's first prompt, as RingFrame
/// titles it: `first` says a session's title, and the line it was cut from
/// when it was cut.
pub fn first_prompt_titles(
    rows: &mut [Row],
    first: impl Fn(&str) -> Option<(String, Option<String>)>,
) {
    for row in rows.iter_mut().filter(|r| r.title.is_none()) {
        let Some((title, whole)) = first(&row.id) else { continue };
        (row.title, row.whole) = (Some(title), whole);
    }
}

/// Where an earlier session is listed, by the Mac's local date of its `last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Today,
    Yesterday,
    /// The seven days before yesterday.
    Week,
    Earlier,
}

impl Group {
    /// `offset` is the Mac's distance from UTC, in milliseconds.
    pub fn of(at: i64, now: i64, offset: i64) -> Self {
        match local_day(now, offset) - local_day(at, offset) {
            ..=0 => Group::Today,
            1 => Group::Yesterday,
            2..=8 => Group::Week,
            _ => Group::Earlier,
        }
    }
}

/// Whether a row is one a search for `q` finds: a substring of its latest
/// Ask's title, its harness or its id, whatever the case.
pub fn matches(row: &Row, q: &str) -> bool {
    let q = q.to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&q);
    row.title.as_deref().is_some_and(has) || has(&row.harness) || has(&row.id)
}

/// A session's id as a row shows it: its first eight characters.
pub fn short(id: &str) -> &str {
    id.char_indices().nth(8).map_or(id, |(i, _)| &id[..i])
}

/// A time as short as it can be: its time of day when it is of today, else
/// with its day.
pub fn when(at: i64, now: i64, offset: i64) -> String {
    match Group::of(at, now, offset) {
        Group::Today => clock(at + offset),
        _ => day_time(at, now, offset),
    }
}

/// A time with its day, as an agent's row reads it: `Today 11:29`,
/// `Yesterday 18:40`, or its date, `Nov 12 08:15`, with the year when it is
/// not this one, `Dec 30 2025 08:15`.
pub fn day_time(at: i64, now: i64, offset: i64) -> String {
    format!("{} {}", day(at, now, offset), clock(at + offset))
}

/// A time to come, as short as it can be: its time of day when it is today,
/// else with its day.
pub fn next_when(at: i64, now: i64, offset: i64) -> String {
    match local_day(at, offset) == local_day(now, offset) {
        true => clock(at + offset),
        false => next_day_time(at, now, offset),
    }
}

/// A time to come with its day: `Today 07:00`, `Tomorrow 07:00`, or its
/// date, `Dec 26 07:00`.
pub fn next_day_time(at: i64, now: i64, offset: i64) -> String {
    let day = match local_day(at, offset) - local_day(now, offset) {
        0 => crate::words::word("time.day_today").into(),
        1 => crate::words::word("time.day_tomorrow").into(),
        _ => day(at, at + 2 * 24 * 60 * 60 * 1000, offset),
    };
    format!("{day} {}", clock(at + offset))
}

/// The day of a time: `Today`, `Yesterday`, `Nov 12`, `Dec 30 2025`.
pub fn day(at: i64, now: i64, offset: i64) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match Group::of(at, now, offset) {
        Group::Today => return crate::words::word("time.day_today").into(),
        Group::Yesterday => return crate::words::word("time.day_yesterday").into(),
        Group::Week | Group::Earlier => {}
    }
    let date = crate::turns::stamp(at + offset);
    let (year, month, day) = (&date[..4], &date[5..7], &date[8..10]);
    let month = MONTHS[month.parse::<usize>().unwrap_or(1).clamp(1, 12) - 1];
    let day = day.trim_start_matches('0');
    match year == &crate::turns::stamp(now + offset)[..4] {
        true => format!("{month} {day}"),
        false => format!("{month} {day} {year}"),
    }
}

/// Days since the epoch on the Mac's calendar.
pub(crate) fn local_day(at: i64, offset: i64) -> i64 {
    (at + offset).div_euclid(24 * 60 * 60 * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_to_come_says_today_tomorrow_or_its_date() {
        let hour = 60 * 60 * 1000;
        let now = 1_766_480_400_000; // 2025-12-23 09:00 UTC
        assert_eq!(next_day_time(now + 2 * hour, now, 0), "Today 11:00");
        assert_eq!(next_day_time(now + 22 * hour, now, 0), "Tomorrow 07:00");
        assert_eq!(next_day_time(now + 70 * hour, now, 0), "Dec 26 07:00");
        // 21:00 by UTC is the next morning seven hours east.
        assert_eq!(next_day_time(now + 12 * hour, now, 0), "Today 21:00");
        assert_eq!(next_day_time(now + 12 * hour, now, 7 * hour), "Tomorrow 04:00");
    }
    use crate::turns::{Session, Turn};

    fn turns(first: i64, latest: Turn, at: i64) -> Session {
        let used = !matches!(latest, Turn::Ready | Turn::Ended);
        Session { harness: "codex".into(), id: "s".into(), first, latest, at, failed: false, used }
    }

    #[test]
    fn a_session_was_used_once_it_held_a_conversation() {
        assert_eq!(last_used(None, None), None);
        assert_eq!(last_used(Some(&turns(5, Turn::Ready, 5)), None), None, "only ready");
        assert_eq!(last_used(Some(&turns(5, Turn::Ended, 9)), None), None, "it only ended");
        assert_eq!(last_used(Some(&turns(5, Turn::TurnEnded, 9)), None), Some(9));
        assert_eq!(last_used(Some(&turns(5, Turn::Ready, 5)), Some(7)), Some(7), "a prompt");
        assert_eq!(last_used(Some(&turns(5, Turn::Working, 6)), Some(7)), Some(7), "the later");
    }

    // --- The session index -------------------------------------------------

    const MIN: i64 = 60_000;
    const DAY: i64 = 24 * 60 * MIN;
    /// 2026-10-08T12:00:00Z, a Thursday.
    const NOON: i64 = 1_791_460_800_000;

    fn heard(harness: &str, id: &str, first: i64, latest: Turn, at: i64) -> Heard {
        Heard {
            session: turns(first, latest, at).named(harness, id),
            process: None,
            streamed: false,
        }
    }

    impl Session {
        fn named(mut self, harness: &str, id: &str) -> Self {
            self.harness = harness.into();
            self.id = id.into();
            self
        }
    }

    fn with_process(mut h: Heard, pid: u32, start: &str) -> Heard {
        h.process = Some(Process { pid, start: start.into() });
        h
    }

    fn asked(id: &str, title: &str, session: &str, at: &str) -> Unit {
        Unit {
            ask_id: id.into(),
            title: title.into(),
            harness: "claude-code".into(),
            session_ref: Some(session.into()),
            asked_at: at.into(),
            ..Default::default()
        }
    }

    fn pane(pane: u32, harness: &str, session: &str, running: bool) -> Started {
        let mut p = Started::new(pane, harness, NOON - 60 * MIN, None);
        let how = crate::turns::How::Signalled;
        p.session = Some(crate::turns::Bound { session: session.into(), how });
        p.running = running;
        p
    }

    const DEAD: &dyn Fn(&Process) -> bool = &|_| false;

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn the_receipts_name_their_latest_process() {
        let text = [
            r#"{"event":"ready","session":"s","time":"2026-10-08T10:00:00.000Z","harness":"codex","pid":41,"pid_start":"41.1"}"#,
            r#"{"event":"working","session":"s","time":"2026-10-08T10:01:00.000Z","harness":"codex"}"#,
            r#"{"event":"working","session":"s","time":"2026-10-08T11:00:00.000Z","harness":"codex","pid":97,"pid_start":"97.2"}"#,
            "{torn",
        ]
        .join("\n");
        assert_eq!(process(&text), Some(Process { pid: 97, start: "97.2".into() }));
        assert_eq!(process(r#"{"event":"ready","session":"s"}"#), None);
    }

    /// A hook under a harness's shared server records no
    /// process, and that newest line is where the session is now: an older
    /// line's process (the server, before its harness file named it) no
    /// longer holds it.
    #[test]
    fn a_newest_line_with_no_process_names_none() {
        let text = [
            r#"{"event":"working","session":"s","time":"2026-10-12T04:30:00.000Z","harness":"codex","pid":45927,"pid_start":"1.1"}"#,
            r#"{"event":"turn_ended","session":"s","time":"2026-10-12T05:00:00.000Z","harness":"codex"}"#,
        ]
        .join("\n");
        assert_eq!(process(&text), None);
    }

    /// A session run in another program (receipts, no pane) is a row, with
    /// its harness, turn, latest Ask's title and last time.
    #[test]
    fn a_session_another_program_runs_is_a_row() {
        let alive = |p: &Process| p.pid == 41 && p.start == "41.1";
        let h = with_process(
            heard("claude-code", "s1", NOON, Turn::Working, NOON + 5 * MIN),
            41,
            "41.1",
        );
        let units = [
            asked("ask_1", "readme fix", "s1", "2026-10-08T12:01:00Z"),
            asked("ask_2", "fix login", "s1", "2026-10-08T12:02:00Z"),
            asked("ask_3", "elsewhere", "s9", "2026-10-08T12:03:00Z"),
        ];
        let rows = index(&[h], &[], &units, &alive);
        assert_eq!(
            rows,
            [Row {
                id: "s1".into(),
                harness: "claude-code".into(),
                account: None,
                state: State::Running,
                turn: Some(Turn::Working),
                started: NOON,
                last: NOON + 5 * MIN,
                title: Some("fix login".into()),
                whole: None,
                asks: 2,
                pane: None,
                resumable: true,
            }]
        );
        assert!(index(&[], &[], &units, &alive).is_empty(), "no receipt, no pane: no row");
    }

    #[test]
    fn a_session_no_ask_titled_is_titled_by_its_first_prompt() {
        let units = [asked("ask_1", "fix login", "s1", "2026-10-08T12:01:00Z")];
        let mut rows = index(
            &[
                heard("claude-code", "s1", NOON, Turn::Ready, NOON),
                heard("codex", "c1", NOON, Turn::TurnEnded, NOON),
            ],
            &[],
            &units,
            DEAD,
        );
        first_prompt_titles(&mut rows, |id| match id {
            "s1" => Some(("the first pro…".into(), Some("the first prompt".into()))),
            "c1" => Some(("why does CI…".into(), Some("why does CI fail on main".into()))),
            _ => None,
        });
        let title = |id: &str| rows.iter().find(|r| r.id == id).and_then(|r| r.title.clone());
        let whole = |id: &str| rows.iter().find(|r| r.id == id).and_then(|r| r.whole.clone());
        assert_eq!(title("s1").as_deref(), Some("fix login"), "an Ask's title wins");
        assert_eq!(whole("s1"), None, "the first prompt is not what it is called by");
        assert_eq!(title("c1").as_deref(), Some("why does CI…"));
        assert_eq!(whole("c1").as_deref(), Some("why does CI fail on main"));
    }

    /// An app's own terminal and its session with no terminal each start a new one while nothing was
    /// said: those hold nothing to read or go on with.
    #[test]
    fn a_session_in_which_nothing_was_said_is_no_row_unless_an_agent_holds_it() {
        let empty = [
            heard("claude-code", "e1", NOON, Turn::Ready, NOON),
            heard("claude-code", "e2", NOON, Turn::Ended, NOON + MIN),
        ];
        assert!(index(&empty, &[], &[], DEAD).is_empty());
        let rows = index(&empty, &[pane(2, "claude-code", "e2", true)], &[], DEAD);
        assert_eq!((ids(&rows), rows[0].pane, rows[0].resumable), (vec!["e2"], Some(2), false));
        // One that another program runs is there while it runs.
        let runs = with_process(empty[0].clone(), 41, "41.1");
        assert_eq!(ids(&index(&[runs], &[], &[], &|_| true)), ["e1"]);
    }

    /// A running pane's session is running whatever its receipts say.
    #[test]
    fn a_running_pane_holds_its_session_running() {
        let h = heard("claude-code", "s1", NOON, Turn::TurnEnded, NOON + MIN);
        let rows =
            index(std::slice::from_ref(&h), &[pane(3, "claude-code", "s1", true)], &[], DEAD);
        assert_eq!((rows[0].state, rows[0].pane), (State::Running, Some(3)));
        assert_eq!(rows[0].turn, Some(Turn::TurnEnded));
        // A pane bound before any receipt: a row from the pane alone.
        let rows = index(&[], &[pane(4, "codex", "c7", true)], &[], DEAD);
        assert_eq!((ids(&rows), rows[0].state, rows[0].turn), (vec!["c7"], State::Running, None));
        assert_eq!(rows[0].started, NOON - 60 * MIN);
        // One whose harness exited has it still, ended, until it is closed.
        let rows = index(&[h], &[pane(3, "claude-code", "s1", false)], &[], DEAD);
        assert_eq!((rows[0].state, rows[0].pane), (State::Ended, Some(3)));
    }

    /// A running pane whose harness has not named a session yet is a row,
    /// with no id; one that has exited is still one, ended, until it is closed.
    #[test]
    fn a_running_pane_with_no_session_yet_is_a_row_with_no_id() {
        let fresh = |pane: u32, running: bool| {
            let mut p = Started::new(pane, "antigravity", NOON - MIN, None);
            p.running = running;
            p
        };
        let rows = index(&[], &[fresh(5, true)], &[], DEAD);
        assert_eq!(
            rows,
            [Row {
                id: String::new(),
                harness: "antigravity".into(),
                account: None,
                state: State::Running,
                turn: None,
                started: NOON - MIN,
                last: NOON - MIN,
                title: None,
                whole: None,
                asks: 0,
                pane: Some(5),
                resumable: false,
            }]
        );
        let rows = index(&[], &[fresh(5, false)], &[], DEAD);
        assert_eq!((rows[0].state, rows[0].pane), (State::Ended, Some(5)));
        // Once its first hook names the session, the pane's row is that one.
        let rows = index(&[], &[pane(5, "antigravity", "a1", true)], &[], DEAD);
        assert_eq!((ids(&rows), rows[0].pane), (vec!["a1"], Some(5)));
    }

    /// Running while the recorded process lives with its start time;
    /// a reused pid is another process; an end on record settles it.
    #[test]
    fn running_or_ended_is_the_recorded_process_or_an_end() {
        let alive = |p: &Process| p.pid == 41 && p.start == "41.1";
        let h = |start: &str| {
            with_process(heard("codex", "c1", NOON, Turn::Working, NOON + MIN), 41, start)
        };
        assert_eq!(index(&[h("41.1")], &[], &[], &alive)[0].state, State::Running);
        assert_eq!(index(&[h("41.9")], &[], &[], &alive)[0].state, State::Ended, "pid reused");
        assert_eq!(index(&[h("41.1")], &[], &[], DEAD)[0].state, State::Ended, "gone");
        let mut ended = h("41.1");
        ended.session.latest = Turn::Ended;
        let row = &index(&[ended], &[], &[], &alive)[0];
        assert_eq!((row.state, row.turn), (State::Ended, None), "the end event settles it");
        let quiet = heard("agy", "a1", NOON, Turn::TurnEnded, NOON + MIN);
        assert_eq!(index(&[quiet], &[], &[], &alive)[0].state, State::Quiet, "nothing to read");
    }

    /// A session its harness's open stream says is
    /// working or waiting runs, though no process of its own holds it; one
    /// the stream says is idle reads "last active", as does a working one no
    /// stream speaks of (an interrupted turn its hooks never ended).
    #[test]
    fn a_stream_saying_working_or_waiting_means_running() {
        let streamed =
            |latest| Heard { streamed: true, ..heard("codex", "c1", NOON, latest, NOON + MIN) };
        assert_eq!(index(&[streamed(Turn::Working)], &[], &[], DEAD)[0].state, State::Running);
        assert_eq!(index(&[streamed(Turn::Waiting)], &[], &[], DEAD)[0].state, State::Running);
        assert_eq!(index(&[streamed(Turn::TurnEnded)], &[], &[], DEAD)[0].state, State::Quiet);
        let hooked = heard("codex", "c1", NOON, Turn::Working, NOON + MIN);
        assert_eq!(index(&[hooked], &[], &[], DEAD)[0].state, State::Quiet);
    }

    #[test]
    fn running_rows_come_first_then_the_rest_newest_first() {
        let alive = |p: &Process| p.pid < 10;
        let mut heard_ = Vec::new();
        for (i, id) in ["e1", "e2", "e3", "e4", "e5"].iter().enumerate() {
            heard_.push(with_process(
                heard("codex", id, NOON, Turn::TurnEnded, NOON + i as i64 * MIN),
                100,
                "x",
            ));
        }
        heard_.push(with_process(heard("codex", "r1", NOON, Turn::Working, NOON - DAY), 1, "x"));
        heard_.push(heard("agy", "q1", NOON, Turn::TurnEnded, NOON + 10 * MIN));
        let rows = index(&heard_, &[pane(2, "claude-code", "r2", true)], &[], &alive);
        assert_eq!(ids(&rows), ["r2", "r1", "q1", "e5", "e4", "e3", "e2", "e1"]);
        // Carried as they are: the running, then the newest ended, any day.
        assert_eq!(ids(&carried(&rows)), ["r2", "r1", "q1", "e5", "e4", "e3", "e2", "e1"]);
    }

    /// Thousands of sessions: every running session and every pane's is
    /// carried, but only the newest 7 ended ones.
    #[test]
    fn thousands_of_sessions_carry_only_the_newest_seven_ended() {
        let mut rows: Vec<Row> = (0..3000)
            .map(|i| Row::of("codex", &format!("b{i:04}"), State::Ended, None, NOON + i))
            .collect();
        rows.extend((0..30).map(|i| {
            Row::of("codex", &format!("r{i:02}"), State::Running, Some(Turn::Working), NOON - DAY)
        }));
        let held = Row { pane: Some(7), ..Row::of("agy", "held", State::Quiet, None, NOON - DAY) };
        rows.push(held);
        rows.push(Row::of("claude", "old", State::Ended, None, NOON - DAY));
        rows.sort_by(order);
        let carried = carried(&rows);
        assert_eq!(carried.len(), 30 + 1 + LATEST_ENDED, "the running, the pane's, seven ended");
        assert!(carried.iter().any(|r| r.id == "held"), "a pane's session is carried");
        let ended: Vec<_> =
            carried.iter().filter(|r| r.id.starts_with('b')).map(|r| r.id.as_str()).collect();
        assert_eq!((ended[0], ended[LATEST_ENDED - 1]), ("b2999", "b2993"), "the newest");
        assert!(carried.iter().all(|r| r.id != "old"), "an older ended one is earlier");
    }

    #[test]
    fn a_change_is_applied_row_by_row_in_the_index_order() {
        let mut rows = vec![
            Row::of("codex", "a", State::Running, Some(Turn::Working), 30),
            Row::of("codex", "b", State::Ended, None, 20),
            Row::of("claude", "c", State::Ended, None, 10),
        ];
        let mut unbound = Row::of("grok", "", State::Running, None, 5);
        unbound.pane = Some(4);
        rows.push(unbound.clone());
        rows.sort_by(order);
        assert_eq!(unbound.key(), "grok/pane 4");
        assert_eq!(rows[0].key(), "codex/a");
        // a ended, c resumed, a new one, and the unbound pane named its session.
        let changed = [
            Row::of("codex", "a", State::Ended, None, 30),
            Row::of("claude", "c", State::Running, Some(Turn::Working), 40),
            Row::of("codex", "d", State::Ended, None, 25),
            Row { pane: Some(4), ..Row::of("grok", "g", State::Running, None, 5) },
        ];
        apply(&mut rows, &changed, &["codex/b".into(), unbound.key()]);
        let got: Vec<_> = rows.iter().map(|r| (r.id.as_str(), r.state)).collect();
        assert_eq!(
            got,
            [
                ("c", State::Running),
                ("g", State::Running),
                ("a", State::Ended),
                ("d", State::Ended)
            ]
        );
    }

    #[test]
    fn a_flag_shaped_directory_is_not_a_row() {
        let rows =
            index(&[heard("codex", "--last --yolo", NOON, Turn::Working, NOON)], &[], &[], DEAD);
        assert!(rows.is_empty());
        let rows = index(&[heard("--x", "c1", NOON, Turn::Working, NOON)], &[], &[], DEAD);
        assert!(rows.is_empty());
    }

    /// Today, yesterday, the seven days before yesterday, and earlier, by
    /// the Mac's local date.
    #[test]
    fn each_date_group_is_by_the_macs_local_date() {
        let seven = 7 * 60 * MIN; // UTC+7: NOON is 19:00 local, Thursday
        assert_eq!(Group::of(NOON, NOON, 0), Group::Today);
        assert_eq!(Group::of(NOON - 12 * 60 * MIN, NOON, 0), Group::Today, "00:00 UTC");
        assert_eq!(Group::of(NOON - 12 * 60 * MIN - MIN, NOON, 0), Group::Yesterday);
        // 23:59 UTC the day before is 06:59 local today.
        assert_eq!(Group::of(NOON - 12 * 60 * MIN - MIN, NOON, seven), Group::Today);
        assert_eq!(Group::of(NOON - 2 * DAY, NOON, 0), Group::Week);
        assert_eq!(Group::of(NOON - 8 * DAY, NOON, 0), Group::Week);
        assert_eq!(Group::of(NOON - 9 * DAY, NOON, 0), Group::Earlier);
        assert_eq!(Group::of(NOON + DAY, NOON, 0), Group::Today, "a clock that moved back");
        assert_eq!(when(NOON + 31 * MIN, NOON + 40 * MIN, 0), "12:31");
        assert_eq!(when(NOON + 31 * MIN, NOON + 40 * MIN, seven), "19:31");
        assert_eq!(when(NOON - DAY, NOON, 0), "Yesterday 12:00");
        assert_eq!(when(NOON - 2 * DAY, NOON, 0), "Oct 6 12:00");
    }

    #[test]
    fn an_agents_time_carries_its_day() {
        let seven = 7 * 60 * MIN;
        assert_eq!(day_time(NOON + 31 * MIN, NOON + 40 * MIN, 0), "Today 12:31");
        assert_eq!(day_time(NOON + 31 * MIN, NOON + 40 * MIN, seven), "Today 19:31");
        assert_eq!(day_time(NOON - DAY, NOON, 0), "Yesterday 12:00");
        assert_eq!(day_time(NOON - 2 * DAY, NOON, 0), "Oct 6 12:00");
        assert_eq!(day_time(NOON - 9 * DAY, NOON, 0), "Sep 29 12:00");
        assert_eq!(day_time(NOON - 300 * DAY, NOON, 0), "Dec 12 2025 12:00");
    }

    #[test]
    fn search_finds_a_title_a_harness_or_an_id_and_nothing_else() {
        let units = [asked("ask_1", "Token Refresh", "c41f9a07", "2026-10-08T12:01:00Z")];
        let rows = index(
            &[
                heard("claude-code", "c41f9a07", NOON, Turn::TurnEnded, NOON),
                heard("codex", "5be2d8f4", NOON, Turn::TurnEnded, NOON),
            ],
            &[],
            &units,
            DEAD,
        );
        let found = |q: &str| {
            rows.iter().filter(|r| matches(r, q)).map(|r| r.id.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(found("token"), ["c41f9a07"]);
        assert_eq!(found("CODEX"), ["5be2d8f4"]);
        assert_eq!(found("5be2"), ["5be2d8f4"]);
        assert_eq!(found(""), ["5be2d8f4", "c41f9a07"], "equal times, by id");
        assert!(found("ended").is_empty(), "its state is not searched");
        assert_eq!(short("c41f9a07-1d1f-4e"), "c41f9a07");
    }
}
