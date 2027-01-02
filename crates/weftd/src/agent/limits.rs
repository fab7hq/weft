//! What is left of the person's plan, asked of the app with no session: by its
//! own command, or in its protocol. No model is called.

use std::path::Path;

use weft_core::headless::Speaks;
use weft_core::limits::Limit;

use super::account::{last_answer, printed};
use super::{app_server, stream_json};
use crate::harness::Harness;

/// `folder` is Weft's own and empty. None when it could not be asked, or its
/// file does not say how.
pub fn limits(h: &Harness, folder: &Path) -> Option<Vec<Limit>> {
    let says = h.limits.as_ref()?;
    let answer = match h.headless.speaks {
        _ if !says.command.is_empty() => printed(h, &h.argv(&says.command), Some(folder))?,
        Speaks::StreamJson => {
            let command = h.argv(&h.headless.command);
            last_answer(h, &command, &[stream_json::asks_limits()], Some(folder))?
        }
        Speaks::AppServer => {
            let command = h.argv(&h.headless.command);
            last_answer(h, &command, &app_server::asks_limits(), Some(folder))?
        }
        Speaks::Acp => return None,
    };
    Some(says.read(&answer))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use weft_core::harness::fixture;

    use super::*;

    /// What `name` tells, its program a script: what it said, and what it was
    /// asked.
    fn told(name: &str, script: &str) -> (Option<Vec<Limit>>, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.sh"), script).unwrap();
        let mut table = fixture::file(name);
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.path().join("app.sh")]);
        let h = Harness::of(name, &table).unwrap();
        let limits = limits(&h, dir.path());
        (limits, std::fs::read_to_string(dir.path().join("asked")).unwrap_or_default())
    }

    fn used(limits: Option<Vec<Limit>>) -> Option<Vec<Option<u8>>> {
        Some(limits?.into_iter().map(|l| l.percent).collect())
    }

    #[test]
    fn an_app_is_asked_the_way_its_file_says_and_nothing_else_of_it() {
        let claude = r#"{"rate_limits":{"limits":[{"group":"session","percent":5}]}}"#;
        let (limits, asked) = told(
            "claude-code",
            &format!(
                r#"read -r line; echo "$line" > asked
echo '{{"type":"system"}}'
echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"limits","response":{claude}}}}}'
read -r _"#
            ),
        );
        assert_eq!(used(limits), Some(vec![Some(5)]));
        assert!(asked.contains("get_usage") && !asked.contains(r#""user""#), "{asked}");

        let codex = r#"{"rateLimits":{"primary":{"usedPercent":3,"windowDurationMins":10080}}}"#;
        let (limits, asked) = told(
            "codex",
            &format!(
                r#"read -r line; echo '{{"id":1,"result":{{}}}}'; read -r line; read -r line; echo "$line" > asked
echo '{{"id":2,"result":{codex}}}'; read -r _"#
            ),
        );
        assert_eq!(used(limits), Some(vec![Some(3)]));
        assert!(asked.contains("account/rateLimits/read"), "{asked}");

        let agy = r#"{"command":{"data":{"groups":[{"name":"A","buckets":[{"window":"5h","remaining_fraction":0.98}]}]}}}"#;
        let (limits, asked) = told("antigravity", &format!("echo \"$*\" > asked; echo '{agy}'"));
        assert_eq!(used(limits), Some(vec![Some(2)]));
        assert_eq!(asked, "usage --json\n");

        let grok = r#"{"status":"ok","plan":"Free","period":null,"usedPercent":40.5}"#;
        let (limits, asked) = told("grok", &format!("echo \"$*\" > asked; echo '{grok}'"));
        assert_eq!(used(limits), Some(vec![Some(41)]));
        assert_eq!(asked, "usage --json\n");
    }

    #[test]
    fn an_app_that_fails_says_nothing_and_one_without_a_plan_has_no_limit() {
        for name in ["antigravity", "grok"] {
            assert_eq!(told(name, "echo '{}'; exit 2").0, None, "{name}");
            assert_eq!(told(name, "echo 'sign in first'").0, None, "{name}");
            assert_eq!(
                told(name, r#"echo '{"status":"apiKey","usedPercent":null}'"#).0,
                Some(vec![])
            );
        }
        let no = r#"read -r _; echo '{"type":"control_response","response":{"subtype":"error","request_id":"limits","error":"no"}}'; read -r _"#;
        assert_eq!(told("claude-code", no).0, None);
        assert_eq!(told("codex", "read -r _; echo '{\"id\":1,\"error\":{}}'").0, None);
    }
}
