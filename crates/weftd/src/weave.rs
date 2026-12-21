//! `weft ask`, `weft ready` and `weft weave`: a weave's verbs, run in a
//! lead's pane or the person's shell. Each is one call to weftd, naming the
//! pane Weft started this shell in and its token; the answer is JSON on
//! stdout. Exit 0 on an answer, 2 on a refusal (`{"refused", "why"}`).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use weft_proto::{Call, Line, PROTOCOL, WeaveVerb};

use crate::signal::Where;

/// How long a verb waits for weftd: an Ask is answered once RingFrame has
/// recorded it.
const ANSWER_WAIT: Duration = Duration::from_secs(120);

/// Run one verb; `args` starts with the verb's name, `here` is the folder it
/// was run in. Returns the exit code.
pub fn run(args: &[String], at: &Where, here: &Path, out: &mut impl Write) -> i32 {
    let answer = parse(args, here).and_then(|verb| {
        let pane = at.pane.as_deref().and_then(|p| p.parse().ok());
        let session = shared_session(&at.harnesses);
        call(&at.socket, Call::Weave { pane, token: at.token.clone(), session, verb })
    });
    let (code, said) = match answer {
        Ok(v) => (0, v),
        Err((refused, why)) => (2, json!({"refused": refused, "why": why})),
    };
    let _ = writeln!(out, "{said}");
    code
}

const USAGE: &str = "weft ask <agent> [--from SRC] [--after ITEM [--build PLAN]] [TEXT] | \
                     weft unask STEP | weft wake ITEM HH:MM[Z]|30m TEXT | weft unwake ITEM HH:MM[Z] | \
                     weft ready --item ITEM [--not-done | --without AGENT ...] TEXT | \
                     weft weave [--item ITEM | --step STEP | making | coach NAME | \
                     learned [--weft] TEXT | \
                     start|stop|check|test|status NAME | new NAME [--template T | --self] [--yes]]";

/// The words that start a weave's verb, as `weft <verb>`.
const VERBS: [&str; 6] = ["ask", "unask", "wake", "unwake", "ready", "weave"];

/// The session this verb runs for, by the variable its harness file's
/// `session_env` names, when it runs under that harness's shared server:
/// there `$WEFT_PANE` is the pane that started the server, whichever agent
/// runs it. weftd checks the server for itself.
fn shared_session(harnesses: &Path) -> Option<String> {
    let files = std::fs::read_dir(harnesses).ok()?.flatten();
    files.filter(|f| f.path().extension().is_some_and(|e| e == "toml")).find_map(|f| {
        let table: toml::Table = std::fs::read_to_string(f.path()).ok()?.parse().ok()?;
        let var = table.get("session_env")?.as_str()?;
        let session = std::env::var(var).ok().filter(|s| !s.is_empty())?;
        let program = table.get("program")?.as_str()?;
        let server: Vec<String> = table
            .get("server_args")?
            .as_array()?
            .iter()
            .filter_map(|w| w.as_str().map(String::from))
            .collect();
        let held = crate::process::harness(program, &server);
        (held == crate::process::Holder::Server).then_some(session)
    })
}

/// Whether `weft <word>` is one of a weave's verbs.
pub fn is_verb(word: &str) -> bool {
    VERBS.contains(&word)
}

fn usage() -> (String, String) {
    ("usage".into(), USAGE.into())
}

/// The verb these words name.
fn parse(args: &[String], here: &Path) -> Result<WeaveVerb, (String, String)> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let folder = here.display().to_string();
    let text = |rest: &[&str]| Some(rest.join(" ")).filter(|t| !t.trim().is_empty());
    Ok(match words.as_slice() {
        ["ask", agent, rest @ ..] => {
            let (mut from, mut after, mut build, mut words) = (None, None, None, Vec::new());
            let mut rest = rest.iter();
            while let Some(word) = rest.next() {
                let mut value = || rest.next().map(|v| v.to_string()).ok_or_else(usage);
                match *word {
                    "--from" => from = Some(value()?),
                    "--after" => after = Some(value()?),
                    "--build" => build = Some(value()?),
                    _ => words.push(*word),
                }
            }
            // A Build says what it builds: its words may be left out.
            let text = match (text(&words), &build) {
                (Some(text), _) => text,
                (None, Some(plan)) if after.is_some() => format!("Build {plan}."),
                _ => return Err(usage()),
            };
            WeaveVerb::Ask { agent: agent.to_string(), from, after, text, build }
        }
        ["unask", step] => WeaveVerb::Unask { step: step.to_string() },
        ["unwake", item, at] => WeaveVerb::Unwake { item: item.to_string(), at: at.to_string() },
        ["wake", item, at, rest @ ..] => WeaveVerb::Wake {
            item: item.to_string(),
            at: at.to_string(),
            text: text(rest).ok_or_else(usage)?,
        },
        ["ready", "--item", item, rest @ ..] => {
            let (not_done, mut rest) = match rest {
                ["--not-done", rest @ ..] => (true, rest),
                rest => (false, rest),
            };
            let mut without = Vec::new();
            while let ["--without", agent, more @ ..] = rest
                && !not_done
            {
                without.push(agent.to_string());
                rest = more;
            }
            WeaveVerb::Ready {
                item: item.to_string(),
                text: text(rest).ok_or_else(usage)?,
                without,
                not_done,
            }
        }
        ["weave", "coach", name] => WeaveVerb::Coach { name: name.to_string() },
        ["weave", "learned", rest @ ..] => {
            let (weft, rest) = match rest {
                ["--weft", rest @ ..] => (true, rest),
                rest => (false, rest),
            };
            WeaveVerb::Learned { text: text(rest).ok_or_else(usage)?, weft }
        }
        ["weave"] => WeaveVerb::State { item: None, step: None },
        ["weave", "--item", item] => WeaveVerb::State { item: Some(item.to_string()), step: None },
        ["weave", "--step", step] => WeaveVerb::State { item: None, step: Some(step.to_string()) },
        ["weave", "start", name] => WeaveVerb::Start { folder, name: name.to_string() },
        ["weave", "stop", name] => WeaveVerb::Stop { folder, name: name.to_string() },
        ["weave", "check", name] => WeaveVerb::Check { folder, name: name.to_string() },
        ["weave", "test", name] => WeaveVerb::Test { folder, name: name.to_string() },
        ["weave", "status", name] => WeaveVerb::Status { folder, name: name.to_string() },
        ["weave", "making"] => WeaveVerb::Making,
        ["weave", "new", name, rest @ ..] => {
            let (mut template, mut self_lead, mut write) = (None, false, false);
            let mut rest = rest.iter();
            while let Some(word) = rest.next() {
                match *word {
                    "--template" => template = Some(rest.next().ok_or_else(usage)?.to_string()),
                    "--self" => self_lead = true,
                    "--yes" => write = true,
                    _ => return Err(usage()),
                }
            }
            WeaveVerb::New { folder, name: name.to_string(), template, self_lead, write }
        }
        _ => return Err(usage()),
    })
}

/// Say hello, make the call, and give its answer or its refusal.
fn call(socket: &Path, call: Call) -> Result<Value, (String, String)> {
    let no_weft = |e: std::io::Error| ("no_weft".to_string(), format!("Weft is not running: {e}"));
    let mut stream = UnixStream::connect(socket).map_err(no_weft)?;
    stream.set_read_timeout(Some(ANSWER_WAIT)).map_err(no_weft)?;
    let mut reader = BufReader::new(stream.try_clone().map_err(no_weft)?);
    let hello = Call::Hello { client: "weft-cli".into(), protocol: PROTOCOL };
    weft_proto::send(&mut stream, &Line::Call { id: 1, call: hello }.encode()).map_err(no_weft)?;
    answer_to(&mut reader, 1).map_err(no_weft)??;
    weft_proto::send(&mut stream, &Line::Call { id: 2, call }.encode()).map_err(no_weft)?;
    answer_to(&mut reader, 2).map_err(no_weft)?
}

/// The answer to call `id`, passing over events.
fn answer_to(
    reader: &mut impl BufRead,
    id: u64,
) -> std::io::Result<Result<Value, (String, String)>> {
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        match Line::decode(line.as_bytes()) {
            Some(Line::Result { id: got, result }) if got == id => return Ok(Ok(result)),
            Some(Line::Error { id: got, code, message }) if got == id => {
                return Ok(Err((code, message)));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<WeaveVerb, String> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse(&args, Path::new("/work")).map_err(|(code, _)| code)
    }

    #[test]
    fn each_verb_reads_its_words() {
        let ask = parsed(&["ask", "helper", "--from", "board:1", "Reply", "OK."]);
        let want = WeaveVerb::Ask {
            agent: "helper".into(),
            from: Some("board:1".into()),
            after: None,
            text: "Reply OK.".into(),
            build: None,
        };
        assert_eq!(ask, Ok(want));
        let next = parsed(&["ask", "helper", "--after", "ask_1", "Again."]);
        let want = WeaveVerb::Ask {
            agent: "helper".into(),
            from: None,
            after: Some("ask_1".into()),
            text: "Again.".into(),
            build: None,
        };
        assert_eq!(next, Ok(want));
        let build = parsed(&["ask", "builder", "--after", "ask_1", "--build", "plans/p.md"]);
        let want = WeaveVerb::Ask {
            agent: "builder".into(),
            from: None,
            after: Some("ask_1".into()),
            text: "Build plans/p.md.".into(),
            build: Some("plans/p.md".into()),
        };
        assert_eq!(build, Ok(want), "a Build's words may be left out");
        assert_eq!(parsed(&["weave", "making"]), Ok(WeaveVerb::Making));
        let status = parsed(&["weave", "status", "demo"]);
        assert_eq!(status, Ok(WeaveVerb::Status { folder: "/work".into(), name: "demo".into() }));
        let ready = parsed(&["ready", "--item", "ask_1", "Done."]);
        let want = |text: &str, without: &[&str], not_done| WeaveVerb::Ready {
            item: "ask_1".into(),
            text: text.into(),
            without: without.iter().map(|a| a.to_string()).collect(),
            not_done,
        };
        assert_eq!(ready, Ok(want("Done.", &[], false)));
        let given_up = ["ready", "--item", "ask_1", "--without", "a", "--without", "b", "Done."];
        assert_eq!(parsed(&given_up), Ok(want("Done.", &["a", "b"], false)));
        let gave_up = parsed(&["ready", "--item", "ask_1", "--not-done", "No", "access."]);
        assert_eq!(gave_up, Ok(want("No access.", &[], true)));
        let coach = parsed(&["weave", "coach", "demo"]);
        assert_eq!(coach, Ok(WeaveVerb::Coach { name: "demo".into() }));
        let learned = parsed(&["weave", "learned", "helper", "replies", "in", "a", "line"]);
        let want = WeaveVerb::Learned { text: "helper replies in a line".into(), weft: false };
        assert_eq!(learned, Ok(want));
        let issue = parsed(&["weave", "learned", "--weft", "a", "report", "came", "late"]);
        assert_eq!(issue, Ok(WeaveVerb::Learned { text: "a report came late".into(), weft: true }));
        let unask = parsed(&["unask", "demo/q-2"]);
        assert_eq!(unask, Ok(WeaveVerb::Unask { step: "demo/q-2".into() }));
        let wake = parsed(&["wake", "ask_1", "15:00", "Check", "the", "deploy."]);
        let want = WeaveVerb::Wake {
            item: "ask_1".into(),
            at: "15:00".into(),
            text: "Check the deploy.".into(),
        };
        assert_eq!(wake, Ok(want));
        // Every verb the usage names reaches this parser from `weft`.
        let named: Vec<&str> =
            USAGE.split("weft ").skip(1).filter_map(|v| v.split(' ').next()).collect();
        assert!(named.iter().all(|v| is_verb(v)), "{named:?}");
        assert!(VERBS.iter().all(|v| named.contains(v)), "{named:?}");
        let unwake = parsed(&["unwake", "ask_1", "14:40Z"]);
        assert_eq!(unwake, Ok(WeaveVerb::Unwake { item: "ask_1".into(), at: "14:40Z".into() }));
        let step = parsed(&["weave", "--step", "ask_2"]);
        assert_eq!(step, Ok(WeaveVerb::State { item: None, step: Some("ask_2".into()) }));
        let start = parsed(&["weave", "start", "demo"]);
        assert_eq!(start, Ok(WeaveVerb::Start { folder: "/work".into(), name: "demo".into() }));
        let no_item = &["ask", "builder", "--build", "plans/p.md"][..];
        for wrong in [
            &["ask", "helper"][..],
            &["ready", "ask_1", "x"],
            &["ready", "--item", "ask_1", "--without", "a"],
            &["weave", "go"],
            &["ask"],
            no_item,
            &["wake", "ask_1", "15:00"],
            &["unwake", "ask_1"],
            &["weave", "learned"],
            &["weave", "learned", "--weft"],
        ] {
            assert_eq!(parsed(wrong), Err("usage".into()), "{wrong:?}");
        }
    }

    #[test]
    fn with_no_weft_running_a_verb_is_refused() {
        let at = Where {
            socket: std::env::temp_dir().join("weft-nobody.sock"),
            harnesses: std::env::temp_dir(),
            pane: None,
            token: None,
        };
        let mut out = Vec::new();
        let args = ["ask", "helper", "hi"].map(String::from);
        assert_eq!(run(&args, &at, Path::new("/work"), &mut out), 2);
        let said: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(said["refused"], "no_weft");
    }
}
