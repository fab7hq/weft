//! Which of the bell's notifications were put away, by any client: kept in
//! `notices.json` beside `config.toml`, and told to every client. What there is
//! to notify of, each client reads from what it is shown.

use std::path::{Path, PathBuf};

use weft_core::notice::Away;
use weft_core::onboarding::View;

use super::{Out, Session};

/// The notifications put away, and the file that keeps them.
pub(super) struct Notices {
    path: PathBuf,
    pub(super) away: Away,
}

impl Notices {
    /// As they were kept beside `config`. With none kept, what happened
    /// before now is not news.
    pub(super) fn read(config: &Path) -> Self {
        let path = config.with_file_name("notices.json");
        let kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let found = kept.is_some();
        let notices =
            Notices { away: kept.unwrap_or_else(|| Away::from(crate::turns::now_millis())), path };
        if !found {
            notices.keep();
        }
        notices
    }

    fn keep(&self) {
        let text = serde_json::to_string(&self.away).unwrap_or_default();
        if let Err(e) = crate::state::write_atomic(&self.path, &text) {
            eprintln!("weft: could not keep {}: {e}", self.path.display());
        }
    }
}

impl Session {
    /// Opened or cleared by a client: away for all of them.
    pub(super) fn put_away(&mut self, notices: Vec<(String, i64)>) {
        if self.notices.away.put(notices) {
            self.tell_notices();
        }
    }

    /// What the machine's setup view says is behind, which has no time of its
    /// own: noticed now, unless it was before. A view still being looked up
    /// says nothing of it.
    pub(super) fn behind_noticed(&mut self, view: &serde_json::Value) {
        let Ok(view) = serde_json::from_value::<View>(view.clone()) else { return };
        if view.pending_release || view.weft_latest.is_none() || view.latest.is_none() {
            return;
        }
        let ids: Vec<String> =
            weft_core::notice::updates(&view).into_iter().map(|u| u.id).collect();
        if self.notices.away.sees(&ids, crate::turns::now_millis()) {
            self.tell_notices();
        }
    }

    fn tell_notices(&mut self) {
        self.notices.keep();
        self.clients.broadcast_all(&Out::Notices { away: self.notices.away.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_put_away_is_kept_when_the_machine_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let first = Notices::read(&config);
        assert!(first.away.before > 0, "what happened before the first start is no news");
        let mut again = Notices::read(&config);
        assert_eq!(again.away, first.away, "the first start's time stays");
        assert!(again.away.put(vec![("eval evl_1".into(), again.away.before + 1)]));
        again.keep();
        assert_eq!(Notices::read(&config).away, again.away);
    }
}
