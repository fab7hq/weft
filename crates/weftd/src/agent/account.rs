//! Whether the person is signed in to a harness, by its own answer, and the
//! harness's own login in a terminal. Nothing typed or printed there is read
//! or kept.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;
use weft_core::headless::Speaks;

use super::terminal::Printed;
use super::{acp, app_server};
use crate::harness::Harness;
use crate::pane::Pane;

/// How long a harness has to say it.
const WITHIN: Duration = Duration::from_secs(30);

/// None when it does not say.
pub fn signed_in(h: &Harness) -> Option<bool> {
    let check = &h.sign_in.as_ref()?.check;
    if !check.is_empty() {
        let mut command = command(h, check.iter());
        let mut asked = command.stdout(Stdio::null()).spawn().ok()?;
        let late = end_late(asked.id());
        let answer = asked.wait().ok()?.code().map(|code| code == 0);
        drop(late);
        return answer;
    }
    let how = &h.headless;
    let (asks, says) = match how.speaks {
        Speaks::StreamJson => return None,
        Speaks::AppServer => (app_server::asks_account(), None),
        Speaks::Acp => (acp::asks_account(), Some(how.signed_in.as_ref()?)),
    };
    let answer = last_answer(h, &how.command, &asks)?;
    Some(match says {
        Some(at) => answer.pointer(at).is_some_and(|who| !who.is_null()),
        None => !app_server::signed_out(&answer),
    })
}

/// `h`'s login of `size` (rows, columns), for the person to go through, on
/// the light sheet when `light`.
pub fn sign_in(h: &Harness, size: (u16, u16), light: bool) -> anyhow::Result<(Pane, Printed)> {
    let words = h.sign_in.iter().flat_map(|s| &s.command);
    let args: Vec<&str> = words.map(String::as_str).collect();
    anyhow::ensure!(!args.is_empty(), "{} names no login", h.title);
    let env: Vec<_> = h.unset_env.iter().map(|name| (name.as_str(), None)).collect();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let mut pane = Pane::spawn_args(&h.title, &h.program, &args, &home, &env, size, light)?;
    let printed = pane.stream_output();
    Ok((pane, printed))
}

/// `h`'s program, in a process group of its own: ending that ends what it
/// started too.
pub(super) fn command<'a>(h: &Harness, args: impl Iterator<Item = &'a String>) -> Command {
    use std::os::unix::process::CommandExt as _;
    let mut command = Command::new(&h.program);
    command.args(args).stdin(Stdio::null()).stderr(Stdio::null()).process_group(0);
    for name in &h.unset_env {
        command.env_remove(name);
    }
    command
}

/// The answer to the last of `asks`, each sent once the one before it was
/// answered.
fn last_answer(h: &Harness, args: &[String], asks: &[Value]) -> Option<Value> {
    let mut command = command(h, args.iter());
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    let late = end_late(child.id());
    let mut to = child.stdin.take()?;
    let mut from = BufReader::new(child.stdout.take()?).lines();
    let mut ask = |message: &Value| {
        writeln!(to, "{message}").ok()?;
        let id = message.get("id")?;
        loop {
            let said: Value = serde_json::from_str(&from.next()?.ok()?).unwrap_or_default();
            if said["id"] == *id && said.get("method").is_none() {
                return said.get("result").cloned();
            }
        }
    };
    let mut answer = None;
    for message in asks {
        answer = ask(message);
        if answer.is_none() && message.get("id").is_some() {
            break;
        }
    }
    crate::process::end_group(child.id());
    drop(late);
    let _ = child.wait();
    answer
}

/// Ends the program that leads this process group at [`WITHIN`], or when Weft
/// ends, unless what it returns is dropped first.
pub(super) fn end_late(leader: u32) -> (std::sync::mpsc::Sender<()>, crate::process::Waited) {
    let (done, waits) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if waits.recv_timeout(WITHIN) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            crate::process::end_group(leader);
        }
    });
    (done, crate::process::waits_for(leader))
}

#[cfg(test)]
mod tests {
    use weft_core::harness::fixture::file;

    use super::*;

    /// `name`'s harness file, its program a script that answers as `said`.
    fn app(name: &str, said: &str) -> (tempfile::TempDir, Harness) {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("app.sh");
        std::fs::write(&script, said).unwrap();
        let mut h = Harness::of(name, &file(name)).unwrap();
        h.program = "sh".into();
        let script = script.display().to_string();
        if let Some(s) = &mut h.sign_in
            && !s.check.is_empty()
        {
            s.check.insert(0, script.clone());
        }
        h.headless.command.insert(0, script);
        (dir, h)
    }

    #[test]
    fn an_exit_code_says_it_where_the_app_has_a_check() {
        for (name, words) in [("claude-code", "auth status"), ("antigravity", "login --status")] {
            for (code, answer) in [(0, true), (1, false)] {
                let (_dir, h) =
                    app(name, &format!("[ \"$*\" = '{words}' ] && exit {code}; exit 9"));
                assert_eq!(signed_in(&h), Some(answer), "{name} {code}");
            }
        }
    }

    #[test]
    fn the_others_say_it_in_their_protocol_and_the_persons_own_provider_needs_no_account() {
        let codex = |account: &str| {
            format!(
                "read a; echo '{{\"id\":1,\"result\":{{}}}}'; read b; read c; \
                 echo '{{\"method\":\"told\"}}'; echo '{{\"id\":2,\"result\":{account}}}'; cat"
            )
        };
        let grok = |who: &str| {
            format!("read a; echo '{{\"id\":1,\"result\":{{\"_meta\":{{{who}}}}}}}'; cat")
        };
        for (name, said, answer) in [
            ("codex", codex(r#"{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}"#), true),
            ("codex", codex(r#"{"account":null,"requiresOpenaiAuth":true}"#), false),
            ("codex", codex(r#"{"account":null,"requiresOpenaiAuth":false}"#), true),
            ("grok", grok(r#""defaultAuthMethodId":"cached_token""#), true),
            ("grok", grok(r#""defaultAuthMethodId":null"#), false),
        ] {
            let (_dir, h) = app(name, &said);
            assert_eq!(signed_in(&h), Some(answer), "{name} {said}");
        }
        let (_dir, h) = app("grok", "exit 0");
        assert_eq!(signed_in(&h), None, "it said nothing");
    }
}
