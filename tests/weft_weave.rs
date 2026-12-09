//! `weft ask`, `weft weave start` and the other weave verbs, run as the
//! binary is: from a plain shell, and from the lead's pane, with the pane
//! variables Weft started it with.

mod support;

use std::path::Path;
use std::process::Command;

use serde_json::Value;

const TEAM_MD: &str = "---\nname: demo\ndoes: A lead and a helper\nyou_decide: within_limits\n\
     starts_work: true\n---\nAsk the helper.\n";
const LEAD_MD: &str = "---\nname: lead\nrole: lead\ndoes: Hands out the work\nexecution:\n  \
     harness: claude-code\noutput:\n  expect: Each item ready\n---\n";
const HELPER_MD: &str = "---\nname: helper\ndoes: Replies to what it is asked\nexecution:\n  \
     harness: claude-code\noutput:\n  expect: OK\n---\n";

/// `weft <args>` in `here`, with these variables; its exit code and JSON.
fn weft(here: &Path, args: &[&str], env: &[(&str, String)]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_weft"))
        .args(args)
        .current_dir(here)
        .env_remove("WEFT_PANE")
        .env_remove("WEFT_PANE_TOKEN")
        .envs(env.iter().map(|(k, v)| (k, v)))
        .output()
        .unwrap();
    let said = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code().unwrap_or(-1), said)
}

#[test]
fn ask_is_refused_from_a_plain_shell_and_answered_from_the_leads_pane() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("HOME", &home) };
    let config =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/ringframe/tests/fixtures/config");
    ringframe::workspace::install_config(Some(&config)).unwrap();
    let root = dir.path().join("proj");
    let _git = support::git_repo(&root);
    let root = root.canonicalize().unwrap();
    let weave = root.join(".fab7/weaves/demo");
    std::fs::create_dir_all(weave.join("agents")).unwrap();
    std::fs::write(weave.join("team.md"), TEAM_MD).unwrap();
    std::fs::write(weave.join("agents/lead.md"), LEAD_MD).unwrap();
    std::fs::write(weave.join("agents/helper.md"), HELPER_MD).unwrap();

    let agents = dir.path().join("agents");
    let harnesses = support::stub_harness_proving(&agents, "claude-code");
    let socket = weft::protocol::private_socket("weft-weave");
    let cfg = dir.path().join("config.toml");
    std::fs::write(&cfg, "").unwrap();
    let world = weft::outside::Fixed::new().shared();
    let (listening, read) = (socket.clone(), cfg.clone());
    std::thread::spawn(move || {
        let _ = weft::server::Session::serve_in(&listening, &read, Some(harnesses), world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !weft::protocol::is_live(&socket) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let on_socket = [("WEFT_SOCKET", socket.display().to_string())];

    let (code, said) = weft(&root, &["ask", "helper", "Reply", "OK."], &on_socket);
    assert_eq!((code, &said["refused"]), (2, &"not_a_lead".into()), "{said}");

    let (code, said) = weft(&root, &["weave", "start", "demo"], &on_socket);
    assert_eq!(code, 0, "{said}");
    let lead = said["lead"].as_u64().unwrap() as u32;
    let mut env = on_socket.to_vec();
    env.push(("WEFT_PANE", lead.to_string()));
    env.push(("WEFT_PANE_TOKEN", support::token_of(&agents, lead)));
    let (code, said) = weft(&root, &["ask", "helper", "--from", "board:1", "Reply OK."], &env);
    assert_eq!(code, 0, "{said}");
    assert!(said["item"].as_str().is_some_and(|i| i.starts_with("ask_")), "{said}");
    assert_eq!((&said["step"], &said["state"]), (&said["item"], &"sent".into()));

    let (code, said) = weft(&root, &["weave"], &env);
    assert_eq!(code, 0, "{said}");
    assert_eq!(said["weave"]["weave"], "demo");
    // Stop gives the lead a wrap-up turn; Stop again stops at once.
    let (code, said) = weft(&root, &["weave", "stop", "demo"], &on_socket);
    assert_eq!((code, &said["stopping"]), (0, &true.into()), "{said}");
    let (code, said) = weft(&root, &["weave", "stop", "demo"], &on_socket);
    assert_eq!((code, &said["stopped"]), (0, &true.into()), "{said}");
}
