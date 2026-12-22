//! Authored configuration is TOML; evidence is canonical JSON.
//!
//! Identities of configuration documents are digests of the parsed document's
//! canonical JSON, so comments and formatting never change a profile or
//! catalog identity.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::digest;
use crate::store::canonical;

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ConfigError {}

/// The global config home. Written by `ringframe init --global`, read on every
/// invocation.
pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".fab7").join("rf")
}

/// Synced configuration: a mirror of the bundle. `sync` overwrites it; never
/// edit it.
pub fn config_dir() -> PathBuf {
    home().join("config")
}

pub fn require_config() -> Result<PathBuf, ConfigError> {
    let d = config_dir();
    if !d.join("harnesses").is_dir() {
        return Err(ConfigError(format!(
            "config.absent: no configuration in {}; run `ringframe init --global`",
            d.display()
        )));
    }
    Ok(d)
}

/// A TOML document as the JSON value the rest of the crate reads.
///
/// TOML has no null: a key the document leaves out is absent, which every
/// reader here treats as null. A date or time has no JSON form and is refused
/// rather than guessed at.
pub fn load_toml_text(text: &str, where_: &str) -> Result<Value, ConfigError> {
    let doc: toml::Table = text.parse().map_err(|e| ConfigError(format!("{where_}: {e}")))?;
    to_json(toml::Value::Table(doc)).map_err(|e| ConfigError(format!("{where_}: {e}")))
}

/// Read `path`, refusing when the YAML file it replaced is still beside it.
pub fn load_toml(path: &Path) -> Result<Value, ConfigError> {
    refuse_yaml(path)?;
    let text = std::fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("{}: {e}", path.display())))?;
    load_toml_text(&text, &path.display().to_string())
}

/// Configuration is TOML; a `.yaml` where a `.toml` is read is named, never
/// read or converted.
pub fn refuse_yaml(toml_path: &Path) -> Result<(), ConfigError> {
    match yaml_left(toml_path) {
        Some(detail) => Err(ConfigError(format!("config.yaml_found: {detail}"))),
        None => Ok(()),
    }
}

/// What is wrong when the YAML file `toml_path` replaced is still there.
pub fn yaml_left(toml_path: &Path) -> Option<String> {
    let yaml = toml_path.with_extension("yaml");
    yaml.is_file()
        .then(|| format!("{} is YAML; this release reads {}", yaml.display(), toml_path.display()))
}

/// The stems of the configuration files in `dir`, sorted. A `.yaml` one is
/// listed too, so that reading it refuses by name rather than skipping it.
pub fn stems(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_suffix(".toml").or_else(|| name.strip_suffix(".yaml")).map(str::to_string)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

fn to_json(node: toml::Value) -> Result<Value, String> {
    Ok(match node {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::Number(i.into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .ok_or_else(|| format!("{f} is not a finite number"))?,
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => return Err(format!("unsupported date-time {d}")),
        toml::Value::Array(items) => {
            Value::Array(items.into_iter().map(to_json).collect::<Result<_, _>>()?)
        }
        toml::Value::Table(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| Ok((k, to_json(v)?)))
                .collect::<Result<Map<_, _>, String>>()?,
        ),
    })
}

/// The layers of a person's settings, in order. All one holds for RingFrame is
/// what an Eval's readers must not do (`eval.deny`): the last layer that says
/// so decides it. The rules a layer gave Asks before 0.9 are left alone.
#[derive(Debug, Default)]
pub struct Overrides(Option<(String, Vec<String>)>);

impl Overrides {
    /// `[{"layer": "<name>", "ringframe": {"eval": {"deny": ["…"]}}}, …]`.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let bad = |what: String| ConfigError(format!("--override {what}"));
        let value: Value =
            serde_json::from_str(text).map_err(|e| bad(format!("is not JSON: {e}")))?;
        let Value::Array(items) = value else {
            return Err(bad("must be a list of layers".into()));
        };
        let mut deny = None;
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(mut layer) = item else {
                return Err(bad(format!("layer {i} must be an object")));
            };
            let name = match layer.remove("layer") {
                Some(Value::String(s)) if !s.is_empty() => s,
                _ => return Err(bad(format!("layer {i} needs a \"layer\" name"))),
            };
            let Some(Value::Object(mut ringframe)) = layer.remove("ringframe") else {
                return Err(bad(format!("layer {name} needs a \"ringframe\" object")));
            };
            ringframe.remove("deltas");
            match ringframe.remove("eval") {
                None => {}
                Some(Value::Object(mut eval)) => {
                    let items = match eval.remove("deny") {
                        Some(Value::Array(items)) => items,
                        _ => {
                            return Err(bad(format!(
                                "layer {name}: eval.deny must be a list of rules"
                            )));
                        }
                    };
                    if let Some(key) = eval.keys().next() {
                        return Err(bad(format!("layer {name}: unknown key \"eval.{key}\"")));
                    }
                    let rules = items
                        .into_iter()
                        .map(|r| match r {
                            Value::String(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
                            _ => Err(bad(format!("layer {name}: each eval.deny rule is text"))),
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    deny = Some((name.clone(), rules));
                }
                Some(_) => return Err(bad(format!("layer {name}: eval must be an object"))),
            }
            if let Some(key) = layer.keys().chain(ringframe.keys()).next() {
                return Err(bad(format!("layer {name}: unknown key \"{key}\"")));
            }
        }
        Ok(Overrides(deny))
    }

    /// What an Eval's judges must not do, and the layer that said so, when
    /// any layer did.
    pub fn eval_deny(&self) -> Option<(&str, &[String])> {
        self.0.as_ref().map(|(name, rules)| (name.as_str(), rules.as_slice()))
    }
}

pub fn sha256_of(doc: &Value) -> String {
    digest::sha256_bytes(&canonical(doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(text: &str) -> Value {
        load_toml_text(text, "t.toml").unwrap()
    }

    #[test]
    fn toml_identity_ignores_comments_and_formatting() {
        let a =
            parse("schema = \"x/1\"\nname = \"demo\"   # a comment\nitems = [\"one\", \"two\"]\n");
        let b = parse(
            "# different layout, same document\nitems = [\n  \"one\",\n  \"two\",\n]\nname = 'demo'\nschema = \"x/1\"\n",
        );
        let want = json!({"schema": "x/1", "name": "demo", "items": ["one", "two"]});
        assert_eq!(a, want);
        assert_eq!(b, want);
        assert_eq!(sha256_of(&a), sha256_of(&b));
    }

    #[test]
    fn the_loader_refuses_what_json_cannot_hold_and_an_empty_file_is_empty() {
        let e = load_toml_text("at = 1979-05-27T07:32:00Z\n", "bad.toml").unwrap_err();
        assert!(e.0.starts_with("bad.toml: unsupported date-time"), "{e}");
        let e = load_toml_text("schema: x/1\n", "yaml.toml").unwrap_err();
        assert!(e.0.starts_with("yaml.toml:"), "{e}");
        assert_eq!(load_toml_text("# only a comment\n", "t.toml").unwrap(), json!({}));
    }

    #[test]
    fn a_yaml_file_where_toml_is_read_is_refused_naming_both() {
        let dir = crate::testing::tmp_dir();
        let toml_path = dir.path().join("codex.toml");
        std::fs::write(&toml_path, "schema = \"x/1\"\n").unwrap();
        assert_eq!(load_toml(&toml_path).unwrap(), json!({"schema": "x/1"}));
        std::fs::write(dir.path().join("codex.yaml"), "schema: x/1\n").unwrap();
        std::fs::write(dir.path().join("other.yaml"), "schema: x/1\n").unwrap();
        assert_eq!(stems(dir.path()), ["codex", "other"]);
        for path in [toml_path.clone(), dir.path().join("other.toml")] {
            let e = load_toml(&path).unwrap_err();
            let yaml = path.with_extension("yaml");
            assert!(e.0.starts_with("config.yaml_found: "), "{e}");
            assert!(e.0.contains(&yaml.display().to_string()), "{e}");
            assert!(e.0.contains(&path.display().to_string()), "{e}");
        }
    }

    #[test]
    fn a_yaml_file_left_in_the_synced_mirror_is_refused() {
        use crate::testing::with_config_home;
        with_config_home(|_| {
            let toml_path = config_dir().join("harnesses/codex.toml");
            std::fs::rename(&toml_path, toml_path.with_extension("yaml")).unwrap();
            let e = crate::profiles::load("codex").unwrap_err();
            assert!(e.0.starts_with("config.yaml_found: "), "{e}");
            assert!(e.0.contains("harnesses/codex.yaml"), "{e}");
            assert!(e.0.contains("harnesses/codex.toml"), "{e}");
        });
    }

    /// The conversion's check, made once against the values: each TOML file
    /// digests to what its YAML parsed to, less the nulls TOML cannot hold. A
    /// deliberate change to a file's content changes its line here.
    #[test]
    fn every_shipped_toml_file_holds_what_its_yaml_held() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let shipped = here.join("../../../fab7/products/ringframe");
        let fixture = here.join("tests/fixtures/config");
        let mut roots = vec![(
            fixture,
            vec![
                (
                    "deltas/antigravity.toml",
                    "1ddda693ce7198d1ad82216655dd6a3ed5d8c6ee69afd78c77d64cbbc635ea17",
                ),
                (
                    "deltas/claude-code.toml",
                    "7ae9628082b3b9f6de57826f0372d2cd67179130885ded34d9ca7df7ab640d34",
                ),
                (
                    "deltas/codex.toml",
                    "0a32b0ba145c88d9f562e409d3696d81ea1e072926d1e19ce67f30f24520aebc",
                ),
                (
                    "deltas/practices/software-development.toml",
                    "ece8a0360b9fa982eb463fd345299b9faed15624b2a1671005b30bb6299ee3e6",
                ),
                (
                    "harnesses/antigravity.toml",
                    "19f55a6045e320423294b05dc61a792f143b4726d781e6d62517c041d63f2b31",
                ),
                (
                    "harnesses/claude-code.toml",
                    "2e3b259c93f52d31ed934d893f28ae077edde3f093c2ae41f041d3f9bbd19fb3",
                ),
                (
                    "harnesses/codex.toml",
                    "ce9043d2c4a76771ffbac5bf65f1f88268504be14b89cdd30d154a9dcf73de27",
                ),
                (
                    "harnesses/unknown.toml",
                    "5429a4c337924f7be8e2e555809c67e4bdc8682897804e82135c90b774be7461",
                ),
            ],
        )];
        // The marketplace is checked too when it happens to be beside us.
        if shipped.is_dir() {
            roots.push((
                shipped,
                vec![
                    (
                        "bundle.toml",
                        "86edfeb0c8049460637b2cdfa055690400ab050a06d28482266880d2159823ae",
                    ),
                    (
                        "config/deltas/antigravity.toml",
                        "f3c0a8090df4b9b5f8df7540bdae704284871a569459c035d50b11219d99bd07",
                    ),
                    (
                        "config/deltas/claude-code.toml",
                        "38c818964e6914b80ab394cac51dbf75301f6cd46adb58852bfa854317137d95",
                    ),
                    (
                        "config/deltas/codex.toml",
                        "34c7cc7789a4ec8c3178e45b6476082c4bf88c6cdf9b5ed2ac376d2bacd5da82",
                    ),
                    (
                        "config/deltas/practices/autonomous-trading.toml",
                        "3f996a1c9bdae4f67b8aa377898b63639b72b39e5263bdb7cdafa397ab52fbbb",
                    ),
                    (
                        "config/deltas/practices/software-development.toml",
                        "de6ad1ec4c637e4dea58e55ae218438fc8cd7886ba229e6de7c1a5f8890a9878",
                    ),
                    (
                        "config/harnesses/antigravity.toml",
                        "55154b014d7ee56e1006621c96099f365b3a1341750af17b789143907bcd1e54",
                    ),
                    (
                        "config/harnesses/claude-code.toml",
                        "bfde1bd6817a309cfa71e27931780d46a125c29d0acc3b10d6400414a722cb62",
                    ),
                    (
                        "config/harnesses/codex.toml",
                        "8406a98e63e77b8525857751bd20f5d65d21dc08e633fd025a559ecaf5b8d286",
                    ),
                    (
                        "config/harnesses/unknown.toml",
                        "411ed2e0d3a094f4238a69917e55dddccc265ac3f0d1a8281309382b0d0a01be",
                    ),
                ],
            ));
        }
        for (root, files) in roots {
            for (rel, want) in files {
                let doc = load_toml(&root.join(rel)).unwrap_or_else(|e| panic!("{e}"));
                assert_eq!(sha256_of(&doc), want, "{}", root.join(rel).display());
            }
        }
    }

    #[test]
    fn global_and_project_configuration_share_rf_without_creating_rt() {
        use crate::profiles;
        use crate::testing::{repo, with_config_home, ws_for};
        with_config_home(|home| {
            let repo = repo();
            let ws = ws_for(repo.path());
            assert_eq!(super::home(), home.join(".fab7/rf"));
            assert_eq!(profiles::load("codex").unwrap()["profile_id"], "codex");
            // The project holds no configuration, and the home only the mirror.
            assert!(!ws.rf_dir().join("deltas").exists());
            let mut held: Vec<String> = std::fs::read_dir(home.join(".fab7/rf"))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            held.sort();
            assert_eq!(held, ["config"]);
            assert_eq!(
                std::fs::read_to_string(config_dir().join(".revision")).unwrap().trim(),
                "local"
            );
            assert!(!home.join(".fab7/rt").exists());
            assert!(!ws.root.join(".fab7/rt").exists());
        });
    }

    #[test]
    fn a_malformed_override_is_refused_naming_what_is_wrong() {
        for (text, says) in [
            ("{", "--override is not JSON"),
            (r#"{"layer": "weft"}"#, "--override must be a list of layers"),
            ("[1]", "--override layer 0 must be an object"),
            (r#"[{"ringframe": {}}]"#, r#"--override layer 0 needs a "layer" name"#),
            (r#"[{"layer": "weft"}]"#, r#"--override layer weft needs a "ringframe" object"#),
            (r#"[{"layer": "weft", "ringframe": {"routing": {}}}]"#, r#"unknown key "routing""#),
            (
                r#"[{"layer": "w", "ringframe": {}, "x": 1}]"#,
                r#"--override layer w: unknown key "x""#,
            ),
            (r#"[{"layer": "w", "ringframe": {"eval": []}}]"#, "eval must be an object"),
            (r#"[{"layer": "w", "ringframe": {"eval": {}}}]"#, "eval.deny must be a list"),
            (r#"[{"layer": "w", "ringframe": {"eval": {"deny": [1]}}}]"#, "rule is text"),
            (
                r#"[{"layer": "w", "ringframe": {"eval": {"deny": [], "allow": []}}}]"#,
                r#"unknown key "eval.allow""#,
            ),
        ] {
            let e = Overrides::parse(text).unwrap_err();
            assert!(e.0.contains(says), "{text}: {e}");
        }
        assert!(Overrides::parse("[]").is_ok());
    }

    #[test]
    fn the_last_layer_that_denies_decides_what_judges_must_not_do() {
        let o = Overrides::parse(
            r#"[{"layer": "weft", "ringframe": {"eval": {"deny": ["push", " "]}}}]"#,
        );
        assert!(o.unwrap_err().0.contains("rule is text"));
        let o = Overrides::parse(
            r#"[{"layer": "weft", "ringframe": {"eval": {"deny": ["push"]}}},
                {"layer": "weft-project", "ringframe": {"eval": {"deny": []}}},
                {"layer": "later", "ringframe": {"deltas": {}}}]"#,
        )
        .unwrap();
        assert_eq!(o.eval_deny(), Some(("weft-project", &[][..])));
        assert_eq!(Overrides::parse("[]").unwrap().eval_deny(), None);
    }
}
