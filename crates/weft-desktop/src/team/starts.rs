//! What starts a team's work.

use super::*;

impl Seen<'_> {
    /// Each trigger as its line says it, then the first run of a draft, or
    /// that Start runs it too.
    pub(super) fn starts(&self, team: &team::Settings) -> Vec<Start> {
        let then = self.starts_then(team);
        let then = then.map(|said| Start { said, failed: false, watch: None });
        team.on.iter().map(|t| self.start(t)).chain(then).collect()
    }

    /// One trigger.
    fn start(&self, t: &team::Trigger) -> Start {
        let watched = |c: &Card| c.kind == CardKind::WatchFailed && c.watch == t.watch;
        let failed = t.watch.is_some() && self.view.cards.iter().any(watched);
        let next = t.next.filter(|_| self.view.running && t.at.is_none());
        let short = match (&t.watch, &t.at) {
            (Some(watch), _) => fill("team.watches_short", &[("watch", watch)]),
            (_, Some(at)) => at_said(at, t.zone.as_deref(), &t.days),
            _ => {
                let every = when(t.every.as_deref().unwrap_or_default());
                fill("team.every_short", &[("when", &every)])
            }
        };
        let said = match (failed, next) {
            (true, _) => format!("■ {short}: {}", word("team.failed")),
            (false, Some(next)) => format!("{short} · {}", next_time(next, self.now, self.zone)),
            (false, None) => short,
        };
        Start { said, failed, watch: t.watch.clone() }
    }

    /// What the last line says after the triggers, if anything.
    fn starts_then(&self, team: &team::Settings) -> Option<String> {
        if !self.view.draft {
            let offers = !self.view.trial && !team.on.is_empty();
            return offers.then(|| word("team.or_start").to_string());
        }
        let first = team.on.iter().find(|t| t.at.is_some() || t.every.is_some())?;
        Some(match (&first.at, first.every.as_deref().unwrap_or_default()) {
            (Some(at), _) => fill("team.first_run_at", &[("time", at.trim_end_matches('Z'))]),
            (None, "1d") => fill("team.first_run_in", &[("when", word("team.one_day"))]),
            (None, every) => fill("team.first_run_in", &[("when", &when(every))]),
        })
    }
}
