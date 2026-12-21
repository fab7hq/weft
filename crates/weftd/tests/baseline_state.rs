//! The project states under `tests/fixtures/baseline/state` hold together: each
//! archive holds exactly the files its digests name (Sense's model left out),
//! the two builds made the same Asks and teams, and each build reopened its
//! settled state with its Asks and teams unchanged. Each state's settings are
//! this Weft's too, once its projects' own are taken out.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256};

const BUILDS: [&str; 2] = ["v0.8.5", "dev"];
const STATES: [&str; 2] = ["active", "settled"];
const TEAMS: [&str; 3] = ["panes", "native", "active"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/baseline/state")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every file under `dir`, by its path from `dir`, with its sha256.
fn digests(dir: &Path) -> std::collections::BTreeMap<String, String> {
    let mut all = std::collections::BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let (path, kind) = (e.path(), e.file_type().unwrap());
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() {
                let rel = path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                let sum = Sha256::digest(std::fs::read(&path).unwrap());
                all.insert(rel, sum.iter().map(|b| format!("{b:02x}")).collect());
            }
        }
    }
    all
}

fn unpack(archive: &Path) -> tempfile::TempDir {
    let to = tempfile::tempdir().unwrap();
    let ok =
        Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(to.path()).status().unwrap();
    assert!(ok.success(), "{} does not extract", archive.display());
    to
}

#[test]
fn each_archive_holds_the_files_its_digests_name() {
    for build in BUILDS {
        for state in STATES {
            let dir = root().join(build).join(state);
            let want = read_json(&dir.join("files.json"));
            let got = unpack(&dir.join("state.tar.gz"));
            for (side, under) in [("ws", "ws"), ("home", "home/.fab7")] {
                let have = digests(&got.path().join(under));
                let named = want[side].as_object().unwrap();
                for (file, sum) in named {
                    // Sense's model is the machine's, not the project's: left out.
                    if side == "home"
                        && (file.starts_with("sense/") || file.starts_with("weft/sense/"))
                    {
                        continue;
                    }
                    assert_eq!(
                        have.get(file),
                        sum.as_str().map(str::to_string).as_ref(),
                        "{build}/{state} {under}/{file}"
                    );
                }
                for file in have.keys() {
                    assert!(
                        named.contains_key(file),
                        "{build}/{state} {under}/{file} is not in files.json"
                    );
                }
            }
            assert!(
                got.path().join("ws/.git/HEAD").is_file(),
                "{build}/{state} keeps the workspace's Git"
            );
        }
    }
}

#[test]
fn both_builds_made_the_same_asks_and_teams() {
    let titles = |build: &str| -> Vec<String> {
        let board = read_json(&root().join(build).join("settled/board.json"));
        board["units"]["units"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["title"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(titles("v0.8.5"), titles("dev"));
    assert_eq!(titles("dev").len(), 6, "three of the person's Asks and three teams' steps");
    for build in BUILDS {
        let board = read_json(&root().join(build).join("settled/board.json"));
        for team in TEAMS {
            let items = board["weaves"][team]["items"].as_object();
            assert!(items.is_some_and(|i| !i.is_empty()), "{build}: team {team} has its item");
        }
    }
}

#[test]
fn each_build_reopened_its_settled_state_unchanged() {
    for build in BUILDS {
        let reopen = read_json(&root().join(build).join("reopen.json"));
        assert_eq!(reopen["units_same"], true, "{build}: the Asks");
        for team in TEAMS {
            assert_eq!(reopen["weaves_same"][team], true, "{build}: team {team}");
        }
        let changed: Vec<&str> = reopen["changed"]["ws"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["file"].as_str().unwrap())
            .collect();
        assert_eq!(
            changed,
            [".fab7/weft/panes.json"],
            "{build}: only the panes that ended with weftd"
        );
        assert_eq!(
            reopen["changed"]["home"],
            serde_json::json!([]),
            "{build}: nothing in the home"
        );
    }
}

/// Two projects that disagree, one with a Git note on each Seal, among lines
/// the person wrote.
const OWN_SETTINGS: &str = "\n# kept: mine\n[projects.\"/tmp/one\"]\n\
    routing = { eval = \"codex\" }\nexport = { git_note = true }\n\
    \n[projects.\"/tmp/two\".ringframe.eval]\ndeny = [\"Open .env files.\"]\n";

#[test]
fn each_builds_settings_go_on_without_projects_own_and_come_back_byte_for_byte() {
    for build in BUILDS {
        let state = unpack(&root().join(build).join("settled/state.tar.gz"));
        let weft = state.path().join("home/.fab7/weft");
        let config = weft.join("config.toml");
        let known = weftd::harness::installed(&weft.join("harnesses")).0;
        let read = || weftd::routing::read_at(&config, &known);
        let shipped = std::fs::read_to_string(&config).unwrap();
        let machine = read();
        assert!(machine.retired.is_empty() && machine.ignored.is_empty(), "{build}: {machine:?}");
        assert!(machine.routing().eval_stages.is_some(), "{build}: its judge is still set");

        let old = shipped.replacen("[routing]", &format!("{OWN_SETTINGS}\n[routing]"), 1);
        std::fs::write(&config, &old).unwrap();
        let before = digests(state.path());
        let held = read();
        assert_eq!(held.retired.len(), 2, "{build}");
        assert_eq!(held.routing(), machine.routing(), "{build}: neither project's applies");
        assert_eq!(held.ringframe_override(), machine.ringframe_override(), "{build}");

        weftd::routing::keep_copy(&config).unwrap();
        weftd::routing::change(&config, weft_core::config::without_projects).unwrap();
        assert_eq!(read(), machine, "{build}");
        let lines = |text: &str| -> Vec<String> {
            text.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
        };
        let now = std::fs::read_to_string(&config).unwrap();
        let kept = shipped.replacen("[routing]", "# kept: mine\n[routing]", 1);
        assert_eq!(lines(&now), lines(&kept), "{build}: every other line as it was");

        let after = digests(state.path());
        let moved: Vec<&String> =
            after.keys().filter(|f| before.get(*f) != after.get(*f)).collect();
        let [settings, copy] = moved[..] else { panic!("{build}: {moved:?}") };
        assert_eq!(settings, "home/.fab7/weft/config.toml");
        assert_eq!(before.get(settings), after.get(copy), "{build}: the copy is the original");
        std::fs::rename(state.path().join(copy), &config).unwrap();
        assert_eq!(digests(state.path()), before, "{build}: back as it was");
    }
}
