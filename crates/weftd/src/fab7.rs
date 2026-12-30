//! fab7's release as one unit: RingFrame's configuration and Weft's harness and tool files,
//! installed together from one tag, each recording it in `.revision`.
//!
//! Weft runs with the newest fab7 release whose files it reads, by schema, never by version: a
//! release's `bundle.toml` names each part's schema (`[parts]`), and [`SCHEMAS`] are the ones this
//! Weft reads. At start, a home this Weft cannot read takes the newest release it reads from the
//! network, and only a home with nothing in it falls back to the archive's copy.

use std::path::{Path, PathBuf};

/// Each part of a fab7 release Weft takes, where it goes under `~/.fab7/weft/`, whether a release
/// may lack it, and the schema this Weft reads its files as.
pub const SCHEMAS: [(&str, bool, &str); 4] = [
    ("harnesses", false, "weft.harnesses/5"),
    ("tools", false, "weft.tools/1"),
    ("steps", false, "weft.steps/1"),
    ("weaves", true, "weft.weaves/1"),
];

/// Weft's parts of a fab7 release, and where they go under `home`: the weave templates are
/// optional, so a release without them installs none.
pub fn parts(home: &Path) -> Vec<ringframe::api::Part> {
    SCHEMAS
        .into_iter()
        .map(|(name, optional, schema)| ringframe::api::Part {
            from: format!("weft/{name}"),
            to: home.join(".fab7/weft").join(name),
            optional,
            schema: schema.to_string(),
        })
        .collect()
}

fn read(dir: &Path, file: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(file)).ok().map(|s| s.trim().to_string())
}

/// Whether this Weft runs with what `home` holds: RingFrame's configuration and Weft's files
/// from one release (or one checkout, `local`), each part of the schema this Weft reads.
pub fn runs_with(home: &Path) -> bool {
    let config = home.join(".fab7/rf/config");
    let Some(revision) = read(&config, ".revision") else { return false };
    parts(home).iter().all(|p| {
        read(&p.to, ".revision").as_deref() == Some(&revision)
            && read(&p.to, ".schema").as_deref() == Some(&p.schema)
    })
}

/// Install the newest fab7 release this Weft runs with, whole.
pub fn sync(
    home: &Path,
    progress: &dyn Fn(ringframe::api::SyncStep),
) -> Result<serde_json::Value, ringframe::api::Error> {
    ringframe::api::release_sync_with(None, &parts(home), progress)
}

/// Before the daemon starts: a home this Weft cannot run with takes the newest compatible
/// release from the network; when that cannot be reached and nothing is installed, the copy
/// that came with this Weft (`bundled`, its `ringframe/config` and `weft/` folders) is used,
/// recorded as `bundled <tag>`. A home this Weft runs with is left as it is.
pub fn set_up(home: &Path, bundled: Option<&Path>) {
    if runs_with(home) {
        return;
    }
    if sync(home, &|_| {}).is_ok() {
        return;
    }
    let nothing = !home.join(".fab7/rf/config/.revision").exists();
    if let (true, Some(fab7)) = (nothing, bundled) {
        let _ = ringframe::api::release_sync_with(
            Some(&fab7.join("ringframe/config")),
            &parts(home),
            &|_| {},
        );
    }
}

/// The release Weft's files record, when it is not the configuration's: what `ringframe sync`
/// alone leaves behind, shown as behind until Update installs the release whole.
pub fn apart(home: &Path) -> bool {
    let config = read(&home.join(".fab7/rf/config"), ".revision");
    config.as_deref() != Some("local")
        && parts(home).iter().any(|p| read(&p.to, ".revision") != config)
}

/// Where Weft's archive keeps its fab7 copy, beside the program that is running.
pub fn bundled_beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let fab7 = if dir.ends_with("Contents/MacOS") {
        dir.parent()?.join("Resources/fab7")
    } else {
        dir.join("fab7")
    };
    fab7.is_dir().then_some(fab7)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home with the configuration at `config` and each of Weft's parts at `weft`, of `schema`.
    fn home_with(
        config: Option<&str>,
        weft: Option<&str>,
        schema: &dyn Fn(&str) -> String,
    ) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let rf = home.path().join(".fab7/rf/config");
        std::fs::create_dir_all(&rf).unwrap();
        if let Some(r) = config {
            std::fs::write(rf.join(".revision"), format!("{r}\n")).unwrap();
        }
        for p in parts(home.path()) {
            std::fs::create_dir_all(&p.to).unwrap();
            if let Some(r) = weft {
                std::fs::write(p.to.join(".revision"), format!("{r}\n")).unwrap();
                std::fs::write(p.to.join(".schema"), format!("{}\n", schema(&p.schema))).unwrap();
            }
        }
        home
    }

    #[test]
    fn this_weft_runs_with_one_release_of_the_schemas_it_reads() {
        let same = |s: &str| s.to_string();
        let v = "v0.8.3";
        assert!(runs_with(home_with(Some(v), Some(v), &same).path()));
        assert!(runs_with(home_with(Some("v0.0.1"), Some("v0.0.1"), &same).path()), "any version");
        let bundled = format!("bundled {v}");
        assert!(runs_with(home_with(Some(&bundled), Some(&bundled), &same).path()));
        assert!(runs_with(home_with(Some("local"), Some("local"), &same).path()), "a checkout's");
        assert!(!runs_with(home_with(None, None, &same).path()), "nothing installed");
        assert!(!runs_with(home_with(Some(v), None, &same).path()), "Weft's files from no release");
        assert!(!runs_with(home_with(Some(v), Some("v0.8.2"), &same).path()), "not together");
        let other = |s: &str| s.replace("/1", "/2");
        assert!(!runs_with(home_with(Some(v), Some(v), &other).path()), "a schema it cannot read");
        let before = |s: &str| s.replace("harnesses/5", "harnesses/4");
        assert!(!runs_with(home_with(Some(v), Some(v), &before).path()), "harnesses/4");
    }

    #[test]
    fn files_apart_from_the_configuration_are_behind() {
        let same = |s: &str| s.to_string();
        let v = "v0.8.3";
        assert!(!apart(home_with(Some(v), Some(v), &same).path()));
        assert!(apart(home_with(Some("v9.9.9"), Some(v), &same).path()));
    }
}
