//! The person's accounts, kept beside `config.toml`: `accounts.json`, which
//! only the daemon writes, and the folders Weft made for them, each an app's
//! own to fill. What is in one is never read, copied or deleted here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use weft_core::accounts::{Account, Accounts, OWN};

use crate::harness::Harness;

#[derive(Clone, Default)]
pub struct Kept {
    pub all: Accounts,
    config: PathBuf,
}

impl Kept {
    pub fn read(config: &Path) -> Self {
        let text = std::fs::read_to_string(config.with_file_name("accounts.json"));
        let all = text.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Kept { all, config: config.into() }
    }

    /// Change them, and keep that; what `how` gave.
    pub fn change<T>(&mut self, how: impl FnOnce(&mut Accounts) -> T) -> T {
        let before = self.all.clone();
        let out = how(&mut self.all);
        if self.all != before {
            let text = serde_json::to_string_pretty(&self.all).unwrap_or_default();
            let file = self.config.with_file_name("accounts.json");
            if let Err(e) = crate::state::write_atomic(&file, &text) {
                eprintln!("weft: the accounts are not kept: {e}");
            }
        }
        out
    }

    /// An account's folder; none is the app's own.
    fn home(&self, app: &str, id: &str) -> Option<PathBuf> {
        let made = self.config.with_file_name("accounts").join(app);
        (id != OWN).then(|| made.join(id))
    }

    /// `h`, run as its account of this id.
    pub fn run(&self, h: &Harness, id: &str) -> Harness {
        h.at(self.home(&h.name, id))
    }

    /// `h`, run as the account this session of it is in.
    pub fn session(&self, h: &Harness, session: &str) -> Harness {
        self.run(h, self.all.session(session))
    }

    /// `h` as each of its accounts; as itself alone when it has no accounts.
    pub fn each(&self, h: &Harness) -> Vec<(Account, Harness)> {
        let all = match h.has_accounts() {
            true => self.all.of(&h.name),
            false => Accounts::default().of(&h.name),
        };
        all.into_iter().map(|a| (a.clone(), self.run(h, &a.id))).collect()
    }

    /// The folder of each session that is not in its app's own.
    pub fn homes(&self) -> HashMap<String, PathBuf> {
        let of = |(app, id, session): (&str, &str, &str)| {
            Some((session.to_string(), self.home(app, id)?))
        };
        self.all.sessions().filter_map(of).collect()
    }

    /// Make the folder of a new account, only this user's to read.
    pub fn make(&self, h: &Harness, id: &str) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt as _;
        let Some(home) = self.home(&h.name, id) else { return Ok(()) };
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(home)
    }

    /// Take away the folder of one that nobody signed in to, or whose person
    /// has another account here. Never one that is an account.
    pub fn drop_unused(&self, h: &Harness, id: &str) {
        let known = self.all.knows(&h.name, id);
        if let Some(home) = self.home(&h.name, id).filter(|_| !known) {
            let _ = std::fs::remove_dir_all(home);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::OnThisMachine as _;
    use weft_core::harness::{Harness, fixture};

    fn app(name: &str) -> Harness {
        Harness::of(name, &fixture::file(name)).unwrap()
    }

    #[test]
    fn an_account_is_a_folder_the_app_is_pointed_at_and_its_own_needs_none() {
        let tmp = tempfile::tempdir().unwrap();
        let mut kept = Kept::read(&tmp.path().join("config.toml"));
        for (name, variable) in
            [("claude-code", "CLAUDE_CONFIG_DIR"), ("codex", "CODEX_HOME"), ("grok", "GROK_HOME")]
        {
            let h = app(name);
            assert_eq!(kept.run(&h, OWN).env(), None, "{name} uses its own as it always did");
            let home = tmp.path().join("accounts").join(name).join("x");
            let work = kept.run(&h, "x");
            assert_eq!(work.env(), Some((variable, home.to_string_lossy().into_owned())));
            assert_eq!(work.config_home(), home);
            kept.make(&h, "x").unwrap();
            assert!(home.is_dir());
            kept.change(|a| a.joined(name, "x", "Work", Default::default()));
            kept.drop_unused(&h, "x");
            assert!(home.is_dir(), "an account's folder is never deleted");
            kept.change(|a| a.remove(name, "x"));
            kept.drop_unused(&h, "x");
            assert!(home.is_dir(), "nor is a removed one's");
            kept.make(&h, "y").unwrap();
            kept.drop_unused(&h, "y");
            assert!(!home.with_file_name("y").exists());
        }
        // One that cannot be pointed at another folder has no accounts.
        let h = app("antigravity");
        assert_eq!(kept.run(&h, "x").env(), None);
        assert_eq!(kept.each(&h).len(), 1);
    }

    #[test]
    fn a_session_is_read_in_its_accounts_folder_after_a_restart_too() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config.toml");
        let mut kept = Kept::read(&config);
        kept.change(|a| a.joined("codex", "x", "Work", Default::default()));
        kept.change(|a| a.has_session("s1", "x"));
        let kept = Kept::read(&config);
        let home = tmp.path().join("accounts/codex/x");
        assert_eq!(kept.session(&app("codex"), "s1").home.as_deref(), Some(home.as_path()));
        assert_eq!(kept.session(&app("codex"), "s2").home, None);
        assert_eq!(kept.homes(), HashMap::from([("s1".into(), home)]));
    }
}
