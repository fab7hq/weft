//! This machine's settings: one set for every project on it, and what an
//! upgrade does with the tables projects once had.

use serde_json::{Value, json};

use super::*;

impl Daemon {
    fn config(&self) -> std::path::PathBuf {
        self.dir.path().join("weft/config.toml")
    }

    fn add_to_config(&self, text: &str) -> String {
        let now = format!("{}{text}", std::fs::read_to_string(self.config()).unwrap());
        std::fs::write(self.config(), &now).unwrap();
        now
    }

    fn set(&mut self, scope: &str, key: &[&str], value: Value) -> Result<Value, String> {
        let key = key.iter().map(|k| k.to_string()).collect();
        self.call(Call::ConfigSet { scope: scope.into(), key, value: Some(value) })
    }

    /// The team's one item, with work an Eval can read.
    fn finished_item(&mut self) -> String {
        crate::ringframe::tests::fixture_home();
        let (lead, _) = self.asked("XEDIT Write it.");
        self.step_is("reported");
        let (item, text) = (self.item().0, "Written.".into());
        self.lead_verb(
            lead,
            WeaveVerb::Ready { item: item.clone(), text, without: vec![], not_done: false },
        )
        .unwrap();
        format!("item:{item}")
    }
}

/// Another app to read: what the readers ran on in the one before goes, in the
/// same change, and with the work's own app nothing is left of either.
#[test]
fn the_readers_follow_the_app_that_reads() {
    let mut d = Daemon::with_weave(TEAM_MD);
    let app = &["eval", "debate", "harness"];
    d.set("machine", app, json!("codex")).unwrap();
    d.set("machine", &["eval", "debate", "read", "model"], json!("sol")).unwrap();
    d.set("machine", &["eval", "debate", "read", "effort"], json!("low")).unwrap();
    let said = d.set("machine", app, json!("claude-code")).unwrap();
    let debate = json!({"harness": "claude-code", "read": {"effort": "low"}});
    assert_eq!(said["machine"]["eval"]["debate"], debate);

    let key = app.map(String::from).to_vec();
    let own = Call::ConfigSet { scope: "machine".into(), key, value: None };
    let said = d.call(own).unwrap();
    assert!(said["machine"]["eval"]["debate"]["read"].is_null(), "{}", said["machine"]);
}

#[test]
fn a_setting_is_the_machines_and_a_projects_own_is_refused_before_anything_is_written() {
    let mut d = Daemon::with_weave(TEAM_MD);
    let before = std::fs::read(d.config()).unwrap();
    let root = d.root.display().to_string();
    let refused: [(&str, &[&str]); 5] = [
        ("project", &["routing", "eval"]),
        ("", &["routing", "eval"]),
        ("machine", &["projects", &root, "routing", "eval"]),
        ("project", &["ringframe", "eval", "deny"]),
        ("machine", &["projects"]),
    ];
    for (scope, key) in refused {
        assert_eq!(d.set(scope, key, json!("codex")), Err("scope".into()), "{scope} {key:?}");
    }
    assert_eq!(std::fs::read(d.config()).unwrap(), before);

    let mut other = d.watcher();
    let said = d.set("machine", &["routing", "eval"], json!("codex")).unwrap();
    assert_eq!(said["effective"]["routing"]["acts"]["eval"], "codex");
    assert_eq!(other.call(Call::ConfigGet), said, "the same for every client");
    assert_eq!((said.get("project"), &said["retired"]), (None, &json!([])));
}

#[test]
fn projects_old_settings_apply_nowhere_and_hold_every_eval_until_the_person_has_seen_them() {
    let mut d = Daemon::headless(true);
    let work = d.finished_item();
    let old = format!(
        "\n# mine\n[projects.\"{}\"]\nrouting = {{ eval = \"codex\" }}\nexport = {{ git_note = true }}\n\
         \n[projects.\"/w/other\".ringframe.eval]\ndeny = [\"Open .env files.\"]\n",
        d.root.display()
    );
    let before = d.add_to_config(&old);
    let config = d.call(Call::ConfigGet).unwrap();
    assert_eq!(config["effective"]["routing"]["acts"].get("eval"), None);
    assert_eq!(config["effective"]["ringframe"], Value::Null);
    let retired = config["retired"].as_array().unwrap();
    assert_eq!(retired.len(), 2, "{retired:?}");
    let stops: Vec<&str> = config["what_stops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(stops, ["Read by", "Git notes", "Eval never"]);
    assert_eq!(std::fs::read_to_string(d.config()).unwrap(), before, "looked at only");

    // Each project's work is held, and one setting changed lets none go.
    d.set("machine", &["notify"], json!(false)).unwrap();
    assert_eq!(d.eval(&work, "q1"), Err("settings_review".into()));

    let before = std::fs::read(d.config()).unwrap();
    let after = d.call(Call::ConfigRetire).unwrap();
    assert_eq!((&after["retired"], &after["machine"]["notify"]), (&json!([]), &json!(false)));
    let copies: Vec<_> = std::fs::read_dir(d.config().parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with("config.toml.before-"))
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read(copies[0].path()).unwrap(), before, "byte for byte");
    d.eval(&work, "q1").unwrap();
}

#[test]
fn a_settings_file_that_cannot_be_read_holds_every_eval_and_is_left_alone() {
    let mut d = Daemon::headless(true);
    let work = d.finished_item();
    std::fs::write(d.config(), "not = toml = here").unwrap();
    assert_eq!(d.call(Call::ConfigGet).unwrap()["unreadable"], true);
    assert_eq!(d.eval(&work, "q1"), Err("settings_unreadable".into()));
    assert_eq!(d.set("machine", &["turbo"], json!(true)), Err("config".into()));
    assert_eq!(d.call(Call::ConfigRetire), Err("config".into()));
    assert_eq!(std::fs::read_to_string(d.config()).unwrap(), "not = toml = here");

    // Mended by hand, the next Eval keeps to what the file says now.
    std::fs::write(d.config(), "[ringframe.eval]\ndeny = [\"Push to main.\"]\n").unwrap();
    let eval = d.eval(&work, "q1").unwrap();
    let brief = d.root.join(format!(".fab7/rf/evals/{eval}"));
    let kept = std::fs::read_dir(brief).unwrap().flatten().any(|f| {
        std::fs::read_to_string(f.path()).is_ok_and(|text| text.contains("Push to main."))
    });
    assert!(kept, "its readers are told");
}
