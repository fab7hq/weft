//! Whether the person is signed in to a harness, by its own answer, and the
//! harness's own login in a terminal. Nothing typed or printed there is read
//! or kept.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;
use weft_core::accounts::Who;
use weft_core::headless::Speaks;

use super::terminal::Printed;
use super::{acp, app_server};
use crate::harness::Harness;
use crate::pane::Pane;

/// How long a harness has to say it.
const WITHIN: Duration = Duration::from_secs(60);

/// Whether someone is signed in, none when it does not say; and who, when it
/// says that.
pub fn signed_in(h: &Harness) -> (Option<bool>, Option<Who>) {
    let says = h.sign_in.as_ref().and_then(|s| s.who.as_ref());
    let (is, answer) = account(h);
    let who = says.filter(|_| is != Some(false)).and_then(|says| {
        let said = match says.command.is_empty() {
            true => answer?,
            false => printed(h, &says.command, None)?,
        };
        Some(says.read(&said))
    });
    (is, who)
}

/// Sign out of `h`'s account: false when it did not.
pub fn sign_out(h: &Harness) -> bool {
    let Some(words) = h.sign_in.as_ref().map(|s| &s.out).filter(|w| !w.is_empty()) else {
        return false;
    };
    let Ok(mut asked) = command(h, words.iter()).stdout(Stdio::null()).spawn() else {
        return false;
    };
    let late = end_late(asked.id());
    let done = asked.wait().is_ok_and(|code| code.success());
    drop(late);
    done
}

/// The JSON that one of its commands prints, run in `folder` where it is not
/// to see the person's.
pub(super) fn printed(h: &Harness, words: &[String], folder: Option<&Path>) -> Option<Value> {
    let mut command = command(h, words.iter());
    folder.map(|folder| command.current_dir(folder));
    let asked = command.stdout(Stdio::piped()).spawn().ok()?;
    let late = end_late(asked.id());
    let said = asked.wait_with_output().ok()?;
    drop(late);
    said.status.success().then(|| serde_json::from_slice(&said.stdout).ok())?
}

/// Whether someone is signed in, and its protocol's answer about the account.
fn account(h: &Harness) -> (Option<bool>, Option<Value>) {
    let none = (None, None);
    let Some(sign_in) = &h.sign_in else { return none };
    if !sign_in.check.is_empty() {
        let mut command = command(h, sign_in.check.iter());
        let Ok(mut asked) = command.stdout(Stdio::null()).spawn() else { return none };
        let late = end_late(asked.id());
        let ended = asked.wait().ok().and_then(|ended| ended.code());
        drop(late);
        return (ended.map(|code| code == 0), None);
    }
    let how = &h.headless;
    let (asks, says) = match how.speaks {
        Speaks::StreamJson => return none,
        Speaks::AppServer => (app_server::asks_account(), None),
        Speaks::Acp if how.signed_in.is_none() => return none,
        Speaks::Acp => (acp::asks_account(), how.signed_in.as_ref()),
    };
    let Some(answer) = last_answer(h, &how.command, &asks, None) else { return none };
    let is = match says {
        Some(at) => answer.pointer(at).is_some_and(|who| !who.is_null()),
        None => !app_server::signed_out(&answer),
    };
    (Some(is), Some(answer))
}

/// `h`'s login of `size` (rows, columns), for the person to go through, on
/// the light sheet when `light`.
pub fn sign_in(h: &Harness, size: (u16, u16), light: bool) -> anyhow::Result<(Pane, Printed)> {
    let words = h.sign_in.iter().flat_map(|s| &s.command);
    let args: Vec<&str> = words.map(String::as_str).collect();
    anyhow::ensure!(!args.is_empty(), "{} names no login", h.title);
    let unset = h.unset_env.iter().map(|name| (name.as_str(), None));
    let env: Vec<_> = unset.chain(h.env().map(|(name, value)| (name, Some(value)))).collect();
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
    command.envs(h.env());
    for name in &h.unset_env {
        command.env_remove(name);
    }
    command
}

/// The answer to the last of `asks`, each sent once the one before it was
/// answered.
pub(super) fn last_answer(
    h: &Harness,
    args: &[String],
    asks: &[Value],
    folder: Option<&Path>,
) -> Option<Value> {
    let mut command = command(h, args.iter());
    folder.map(|folder| command.current_dir(folder));
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    let late = end_late(child.id());
    let mut to = child.stdin.take()?;
    let mut from = BufReader::new(child.stdout.take()?).lines();
    let mut ask = |message: &Value| {
        writeln!(to, "{message}").ok()?;
        let id = message.get("id").or_else(|| message.get("request_id"))?;
        loop {
            let said: Value = serde_json::from_str(&from.next()?.ok()?).unwrap_or_default();
            let controlled = &said["response"];
            if said["type"] == "control_response" && controlled["request_id"] == *id {
                return controlled.get("response").cloned();
            }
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
        if let Some(s) = &mut h.sign_in {
            let who = s.who.as_mut().map(|w| &mut w.command);
            for words in who.into_iter().chain([&mut s.check]).filter(|w| !w.is_empty()) {
                words.insert(0, script.clone());
            }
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
                assert_eq!(signed_in(&h).0, Some(answer), "{name} {code}");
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
            assert_eq!(signed_in(&h).0, Some(answer), "{name} {said}");
        }
        let (_dir, h) = app("grok", "exit 0");
        assert_eq!(signed_in(&h), (None, None), "it said nothing");
    }

    /// Who it is, as each app said it on 31 December 2026, the person's own
    /// words replaced.
    #[test]
    fn each_app_says_who_is_signed_in_its_own_way() {
        let claude = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","email":"ada@home.com","orgId":"o-1","orgName":"Ada","subscriptionType":"max"}"#;
        let codex = r#"read a; echo '{"id":1,"result":{}}'; read b; read c; echo '{"id":2,"result":{"account":{"type":"chatgpt","email":"ada@home.com","planType":"plus","workspaceName":"Studio"},"requiresOpenaiAuth":true}}'; cat"#;
        let grok = r#"[ "$1" = whoami ] && echo '{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"ada@home.com","userId":"u"}}' && exit; read a; echo '{"id":1,"result":{"_meta":{"defaultAuthMethodId":"cached_token"}}}'; cat"#;
        let key = r#"read a; echo '{"id":1,"result":{}}'; read b; read c; echo '{"id":2,"result":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}}'; cat"#;
        let who = |email: Option<&str>, org: Option<&str>| Who {
            email: email.map(String::from),
            org: org.map(String::from),
        };
        for (name, said, is) in [
            ("claude-code", format!("echo '{claude}'"), who(Some("ada@home.com"), Some("o-1"))),
            ("codex", codex.into(), who(Some("ada@home.com"), Some("Studio"))),
            ("codex", key.into(), who(None, None)),
            ("grok", grok.into(), who(Some("ada@home.com"), None)),
        ] {
            let (_dir, h) = app(name, &said);
            assert_eq!(signed_in(&h), (Some(true), Some(is)), "{name}");
        }
        let (_dir, h) = app("antigravity", "exit 0");
        assert_eq!(signed_in(&h), (Some(true), None), "it never says who");
    }

    /// Asked as one of the person's accounts, it answers from that folder.
    #[test]
    fn an_app_is_asked_as_the_account_it_is_run_as() {
        let (dir, h) = app("claude-code", r#"printf '{"email":"%s"}' "$CLAUDE_CONFIG_DIR""#);
        let home = dir.path().join("work");
        let who = signed_in(&h.at(Some(home.clone()))).1.unwrap();
        assert_eq!(who.email.as_deref(), home.to_str());
    }
}
