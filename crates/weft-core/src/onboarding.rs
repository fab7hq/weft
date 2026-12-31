//! The Updates view: RingFrame's configuration and every harness
//! Weft has a file for, whether each can be started, whether RingFrame's
//! plugin is in it and current, and the harness's own commands that set it up
//! or catch it up. One place for both.
//!
//! Weft names no harness: the rows are the harness files, by title. The tick
//! is the harness's own answer (readiness), asked again after the commands
//! run, never a command's exit code, and never kept: a kept tick would
//! outlive an uninstall. Signing a harness in is the person's; nothing here
//! asks.

use serde::{Deserialize, Serialize};

use crate::harness::Harness;
use crate::readiness::{Gap, Readiness};
use crate::sync::{Step, older};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// RingFrame's plugin is in it, on, and current.
    Ready { version: Option<String> },
    /// The plugin is in it and an older version than the latest release's.
    Behind { have: String, latest: String },
    /// The plugin is in it, and nobody is signed in to it.
    SignedOut,
    /// The person took every account of it out of Weft.
    NoAccount,
    /// Its program is not on `PATH` and not where the person said.
    NotFound,
    /// It runs; the plugin is not in it, and its file says how to put it there.
    NotSetUp,
    /// It runs; the plugin is not in it, or behind, and its file names no
    /// command that installs or updates it.
    CannotInstall,
    /// It would not say what it has.
    Unknown,
    /// It is being asked what it has, and has not answered yet.
    Checking,
    /// A step is running: its command line.
    Running(String),
    /// A step failed: its command line and the last lines it printed.
    Failed { step: String, said: String },
}

impl State {
    pub fn mark(&self) -> &'static str {
        match self {
            State::Ready { .. } => "✓",
            State::Behind { .. } => "↑",
            State::SignedOut | State::NoAccount => "■",
            State::NotFound | State::NotSetUp | State::CannotInstall => "✗",
            State::Unknown => "?",
            State::Running(_) | State::Checking => "…",
            State::Failed { .. } => "!",
        }
    }

    /// Which of these it is, for a program to choose by.
    pub fn code(&self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(code)) => code,
            Ok(serde_json::Value::Object(of)) => of.keys().next().cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// How it stands in a word or two, for a list of harnesses.
    pub fn label(&self) -> &'static str {
        match self {
            State::Ready { .. } => "Ready",
            State::Behind { .. } => "Plugin behind",
            State::SignedOut => "Signed out",
            State::NoAccount => "No account",
            State::NotFound => "Not found",
            State::NotSetUp => "Not set up",
            State::CannotInstall => "Set up by hand",
            State::Unknown => "Unknown",
            State::Checking => "Checking",
            State::Running(_) => "Setting up",
            State::Failed { .. } => "Failed",
        }
    }

    pub fn words(&self) -> String {
        match self {
            State::Ready { version: Some(v) } => format!("ready · plugin {v}"),
            State::Ready { version: None } => "ready".into(),
            State::Behind { have, latest } => format!("plugin {have} → {latest}"),
            State::SignedOut => "signed out".into(),
            State::NoAccount => "no account".into(),
            State::NotFound => "not found".into(),
            State::NotSetUp => "not set up".into(),
            State::CannotInstall => "Weft cannot do this one: its setup page says how".into(),
            State::Unknown => "would not say whether it is set up".into(),
            State::Checking => "checking".into(),
            State::Running(line) => format!("running: {line}"),
            State::Failed { step, .. } => format!("failed: {step}"),
        }
    }

    /// Why a new agent of this harness is not offered, as the words key the
    /// pickers say beside it. Only a harness that is installed with Weft's
    /// plugin in it is offered (an older plugin is still in it); anything
    /// else, a harness that would not say or is still being asked among
    /// them, is not.
    pub fn not_ready(&self) -> Option<&'static str> {
        match self {
            State::Ready { .. } | State::Behind { .. } => None,
            State::SignedOut => Some("settings.apps.signed_out"),
            State::NoAccount => Some("settings.apps.no_account"),
            State::NotFound => Some("settings.apps.missing"),
            State::NotSetUp | State::CannotInstall | State::Failed { .. } => {
                Some("settings.apps.setup")
            }
            State::Running(_) => Some("settings.apps.setting_up"),
            State::Checking => Some("settings.apps.checking"),
            State::Unknown => Some("settings.apps.unknown"),
        }
    }

    /// What `Enter` does on this row.
    pub fn next(&self) -> Option<Next> {
        match self {
            State::NotFound => Some(Next::Locate),
            State::NotSetUp | State::Failed { .. } => Some(Next::SetUp),
            State::Behind { .. } => Some(Next::Update),
            State::SignedOut => Some(Next::SignIn),
            State::NoAccount => Some(Next::AddAccount),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Ask where its program is.
    Locate,
    /// Run its setup commands.
    SetUp,
    /// Run its update commands.
    Update,
    /// Open its own login.
    SignIn,
    /// The same, for a new account.
    AddAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    pub title: String,
    /// The program Weft runs for it: a name looked up on `PATH`, or where the
    /// person said it is.
    pub program: String,
    pub state: State,
    /// The program's own version, as its `--version` says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The person's accounts of it and how each stands, for an app that can
    /// have several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accounts: Option<Vec<Account>>,
}

/// One account of an app, as Settings and Start show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub state: State,
}

impl Account {
    pub fn new(a: &crate::accounts::Account, state: State) -> Self {
        Account { id: a.id.clone(), name: a.name.clone(), email: a.who.email.clone(), state }
    }
}

/// The first version number a program's `--version` says: digits with at
/// least one dot (`tool-cli 0.163.0` is `0.163.0`).
pub fn program_version(said: &str) -> Option<String> {
    said.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|w| w.trim_matches('.'))
        .find(|w| w.contains('.') && w.split('.').all(|p| !p.is_empty()))
        .map(str::to_string)
}

impl Row {
    /// With the app's own word on whether someone is signed in to it: a row
    /// that could be used otherwise is not while nobody is.
    pub fn signed_in(mut self, answer: Option<bool>) -> Self {
        if answer == Some(false) && self.state.not_ready().is_none() {
            self.state = State::SignedOut;
        }
        self
    }

    /// With its accounts, standing as the best of them does: it can be used as
    /// soon as one can.
    pub fn over(mut self, accounts: Vec<Account>) -> Self {
        let rank = |s: &State| match s {
            State::Ready { .. } => 0,
            State::Behind { .. } => 1,
            State::Checking | State::Running(_) => 2,
            State::SignedOut => 3,
            State::NotSetUp | State::Failed { .. } => 4,
            _ => 5,
        };
        let best = accounts.iter().map(|a| &a.state).min_by_key(|s| rank(s));
        self.state = best.cloned().unwrap_or(State::NoAccount);
        self.accounts = Some(accounts);
        self
    }

    /// The account a new agent takes unless the person picks another: the one
    /// used `last`, else the first that can start.
    pub fn picked(&self, last: Option<&str>) -> Option<&Account> {
        let mut can = self.accounts.iter().flatten().filter(|a| a.state.not_ready().is_none());
        let used = can.clone().find(|a| Some(a.id.as_str()) == last);
        used.or_else(|| can.next())
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().flatten().find(|a| a.id == id)
    }

    /// How it stands, and each of its accounts.
    fn states(&self) -> impl Iterator<Item = &State> {
        std::iter::once(&self.state).chain(self.accounts.iter().flatten().map(|a| &a.state))
    }

    /// The row as the view prints it: the mark, the name, and what it needs.
    pub fn line(&self) -> String {
        format!("{}  {:<14}{}", self.state.mark(), self.title, self.state.words())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// Weft itself: its line, the latest release when it could be reached,
    /// and whether it is behind it.
    #[serde(default)]
    pub weft: String,
    #[serde(default)]
    pub weft_latest: Option<String>,
    #[serde(default)]
    pub weft_behind: bool,
    /// A newer Weft is installed already and starts once no agent runs.
    #[serde(default)]
    pub weft_waiting: bool,
    /// The latest release, and its `rf` version, when it could be reached.
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub plugin: Option<String>,
    /// RingFrame's configuration: what it stands at, and whether a step
    /// catches it up.
    #[serde(default)]
    pub configuration: String,
    #[serde(default)]
    pub configuration_behind: bool,
    /// The latest release has not answered yet: `latest`, `plugin` and
    /// `configuration` say nothing until it has.
    #[serde(default)]
    pub pending_release: bool,
    /// Every harness, by title.
    pub rows: Vec<Row>,
    /// The account used last of each app, by project.
    #[serde(default, skip_serializing_if = "crate::accounts::Last::is_empty")]
    pub last: crate::accounts::Last,
    /// What the last thing the person did came to, when it did not work: a
    /// path that is not a program, a config.toml that could not be edited, a
    /// configuration sync that failed.
    #[serde(default)]
    pub note: Option<String>,
}

impl View {
    /// Why a new agent of this harness is not offered, if it is not: what
    /// its row says. A harness the view has no row for is not known to be
    /// installed, so it is not offered either.
    pub fn not_ready(&self, harness: &str) -> Option<&'static str> {
        match self.rows.iter().find(|r| r.name == harness) {
            Some(r) => r.state.not_ready(),
            None => Some("settings.apps.unknown"),
        }
    }

    /// Nothing is ready and something could be: what makes the view open by
    /// itself. Not while a harness is still answering: it may be ready.
    pub fn wants_setting_up(&self) -> bool {
        !self.rows.is_empty()
            && !self.rows.iter().any(|r| r.state == State::Checking)
            && !self
                .rows
                .iter()
                .any(|r| matches!(r.state, State::Ready { .. } | State::Behind { .. }))
            && self.rows.iter().any(|r| r.state.next().is_some())
    }

    /// Something is behind, or found and not set up: what marks Updates.
    /// A harness that is not on this machine lights nothing.
    pub fn needs_anything(&self) -> bool {
        self.weft_behind
            || self.configuration_behind
            || self
                .rows
                .iter()
                .flat_map(Row::states)
                .any(|s| matches!(s, State::Behind { .. } | State::NotSetUp | State::Failed { .. }))
    }

    /// The mark of Weft's own row: behind, installed and waiting, not asked
    /// yet or out of reach, or current.
    pub fn weft_mark(&self) -> &'static str {
        match () {
            _ if self.weft_behind => "↑",
            _ if self.weft_waiting => "↻",
            _ if self.weft_latest.is_none() => "?",
            _ => "✓",
        }
    }

    /// The mark of RingFrame's row, which is its configuration.
    pub fn configuration_mark(&self) -> &'static str {
        match () {
            _ if self.configuration_behind => "↑",
            _ if self.latest.is_none() => "?",
            _ => "✓",
        }
    }

    /// Both releases were reached and nothing is behind: Weft, RingFrame's
    /// configuration, and every plugin that is in a harness.
    pub fn up_to_date(&self) -> bool {
        !self.pending_release
            && self.weft_latest.is_some()
            && self.latest.is_some()
            && !self.weft_behind
            && !self.weft_waiting
            && !self.configuration_behind
            && !self.rows.iter().flat_map(Row::states).any(|s| matches!(s, State::Behind { .. }))
    }

    /// Whether Update all has anything to run: RingFrame's configuration.
    /// Updating Weft is the person's; each harness is set up, and
    /// its plugin updated, from its own row in Settings › Agent apps.
    pub fn proceeds(&self) -> bool {
        self.configuration_behind
    }

    /// The account a new agent of `app` takes in `project`.
    pub fn picked(&self, project: &str, app: &str) -> Option<&Account> {
        let last = self.last.get(project).and_then(|p| p.get(app));
        self.row(app)?.picked(last.map(String::as_str))
    }

    pub fn row(&self, name: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.name == name)
    }
}

/// The commands that bring this harness to RingFrame's plugin, as its file
/// names them, for what its readiness says: the marketplace then the plugin
/// when the plugin is missing; its marketplace refresh then its update when it
/// is behind the latest release. A harness pinned to a release (`{release}` in
/// its marketplace or install command) installs at `release`, fab7's newest
/// release this Weft runs with (`main` when unknown), and a pinned plugin behind
/// it moves there: taken out with any marketplace, then installed at `release`.
pub fn steps(
    h: &Harness,
    state: Readiness,
    have: Option<&str>,
    latest: Option<&str>,
    release: Option<&str>,
) -> Vec<Step> {
    let release = release.unwrap_or("main");
    let at = |cmd: &[String]| {
        let words: Vec<String> =
            h.argv(cmd).into_iter().map(|w| w.replace("{release}", release)).collect();
        let account = h.env().map(|(name, value)| (name.to_string(), value));
        Step { account, ..Step::new(&h.program, &words) }
    };
    let mut out = Vec::new();
    let missing = matches!(state, Readiness::Missing(Gap::Marketplace | Gap::Plugin));
    let old = matches!(state, Readiness::Ready) && behind(have, latest);
    match &h.install_plugin {
        // The release's plugin goes in from the release's marketplace: ours installed another
        // way, or a marketplace of the same name from another source, is taken out first, or
        // the harness would keep it beside the release's or refuse to add it. Nothing there to
        // take out is no failure, and an add the harness refuses lets its install say.
        Some(install) if missing || (old && pinned(h)) => {
            out.extend(h.uninstall_plugin.iter().map(|u| at(u).may_fail()));
            out.extend(h.remove_marketplace.iter().map(|r| at(r).may_fail()));
            out.extend(h.add_marketplace.iter().map(|a| at(a).may_fail()));
            out.push(at(install));
        }
        // A file that adds the marketplace and names no install.
        None if matches!(state, Readiness::Missing(Gap::Marketplace)) => {
            out.extend(h.add_marketplace.iter().map(|a| at(a)));
        }
        _ if old => {
            if let Some(update) = &h.update_plugin {
                out.extend(h.update_marketplace.iter().map(|r| at(r)));
                out.push(at(update));
            }
        }
        _ => {}
    }
    out
}

/// Whether this harness installs RingFrame's plugin from a fab7 release (`{release}` in its
/// marketplace or its install command).
pub fn pinned(h: &Harness) -> bool {
    [&h.add_marketplace, &h.install_plugin]
        .into_iter()
        .any(|c| c.as_ref().is_some_and(|a| a.iter().any(|w| w.contains("{release}"))))
}

fn behind(have: Option<&str>, latest: Option<&str>) -> bool {
    matches!((have, latest), (Some(h), Some(l)) if older(h, l))
}

/// One harness's row while it is being asked: found, with no answer yet.
pub fn checking(h: &Harness) -> Row {
    Row {
        name: h.name.clone(),
        title: h.title.clone(),
        program: h.program.clone(),
        state: State::Checking,
        version: None,
        accounts: None,
    }
}

/// One harness's row, from what the machine said of it: whether its program
/// was found, and when it was, its readiness and installed `rf` version;
/// `latest` is the latest release's `rf`.
pub fn row(h: &Harness, found: Option<(Readiness, Option<String>)>, latest: Option<&str>) -> Row {
    let state = match found {
        None => State::NotFound,
        Some((Readiness::Ready, Some(have))) if behind(Some(&have), latest) => {
            if h.update_plugin.is_some() || (pinned(h) && h.install_plugin.is_some()) {
                State::Behind { have, latest: latest.unwrap_or_default().to_string() }
            } else {
                State::CannotInstall
            }
        }
        Some((Readiness::Ready, version)) => State::Ready { version },
        Some((Readiness::Unknown, _)) => State::Unknown,
        Some((r @ Readiness::Missing(_), _)) if steps(h, r, None, None, None).is_empty() => {
            State::CannotInstall
        }
        Some((Readiness::Missing(_), _)) => State::NotSetUp,
    };
    Row {
        name: h.name.clone(),
        title: h.title.clone(),
        program: h.program.clone(),
        state,
        version: None,
        accounts: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each harness's `--version` printed in HostLab, 2026-10-19.
    #[test]
    fn a_program_s_version_is_the_first_number_it_says() {
        for (said, version) in [
            ("2.1.302 (Claude Code)\n", "2.1.302"),
            ("codex-cli 0.163.0\n", "0.163.0"),
            ("grok 1.0.62 (1474f9cbdd91)\n", "1.0.62"),
            ("1.4.2\n", "1.4.2"),
        ] {
            assert_eq!(program_version(said).as_deref(), Some(version), "{said}");
        }
        assert_eq!(program_version("no number here"), None);
        assert_eq!(program_version("build 7"), None, "a version has a dot");
    }

    #[test]
    fn only_a_harness_installed_with_the_plugin_in_it_is_offered() {
        let row = |name: &str, state| Row {
            name: name.into(),
            title: name.into(),
            program: name.into(),
            state,
            version: None,
            accounts: None,
        };
        let view = View {
            rows: vec![
                row("claude", State::Ready { version: None }),
                row("codex", State::Behind { have: "0.1".into(), latest: "0.2".into() }),
                row("agy", State::NotFound),
                row("grok", State::NotSetUp),
                row("pi", State::CannotInstall),
                row("q", State::Failed { step: "x".into(), said: String::new() }),
                row("r", State::Running("x".into())),
                row("s", State::Unknown),
                row("t", State::Checking),
            ],
            ..Default::default()
        };
        let offered: Vec<&str> = view
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .filter(|h| view.not_ready(h).is_none())
            .collect();
        assert_eq!(offered, ["claude", "codex"], "installed, with the plugin in it");
        assert_eq!(view.not_ready("agy"), Some("settings.apps.missing"));
        assert_eq!(view.not_ready("grok"), Some("settings.apps.setup"));
        assert_eq!(view.not_ready("r"), Some("settings.apps.setting_up"));
        assert_eq!(view.not_ready("s"), Some("settings.apps.unknown"));
        assert_eq!(view.not_ready("t"), Some("settings.apps.checking"));
        assert_eq!(view.not_ready("no-such-row"), Some("settings.apps.unknown"));
    }

    #[test]
    fn a_row_s_label_is_a_word_or_two() {
        let ready = State::Ready { version: Some("0.2.0".into()) };
        assert_eq!(ready.label(), "Ready");
        assert_eq!(
            State::Behind { have: "0.1".into(), latest: "0.2".into() }.label(),
            "Plugin behind"
        );
        assert_eq!(State::NotFound.label(), "Not found");
    }

    fn harness(name: &str) -> Harness {
        Harness::of(name, &crate::harness::fixture::file(name)).expect(name)
    }

    fn lines(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::line).collect()
    }

    /// A harness is set up and updated by its own commands, each at the fab7 release Weft runs
    /// with: Claude Code, Codex and Grok through a marketplace pinned to it, Antigravity by
    /// installing straight from it. Setting up or moving to the release takes out what is there
    /// of ours first, the plugin and the marketplace, then installs the release's.
    #[test]
    fn a_harness_is_set_up_or_updated_by_its_own_commands() {
        let claude = harness("claude-code");
        for name in ["claude-code", "codex", "grok", "antigravity"] {
            assert!(pinned(&harness(name)), "{name}");
        }
        assert_eq!(
            lines(&steps(
                &claude,
                Readiness::Missing(Gap::Marketplace),
                None,
                Some("0.1.3"),
                Some("v0.8.0")
            )),
            [
                "claude plugin uninstall rf@fab7",
                "claude plugin marketplace remove fab7",
                "claude plugin marketplace add fab7hq/fab7@v0.8.0",
                "claude plugin install rf@fab7 --scope user"
            ]
        );
        let first = steps(&claude, Readiness::Missing(Gap::Marketplace), None, None, None);
        assert!(first[0].may_fail && first[1].may_fail, "nothing to take out is no failure");
        assert_eq!(
            lines(&first)[2],
            "claude plugin marketplace add fab7hq/fab7@main",
            "no release known: the default branch"
        );
        let moved = steps(&claude, Readiness::Ready, Some("0.1.2"), Some("0.1.3"), Some("v0.8.0"));
        assert_eq!(
            lines(&moved),
            [
                "claude plugin uninstall rf@fab7",
                "claude plugin marketplace remove fab7",
                "claude plugin marketplace add fab7hq/fab7@v0.8.0",
                "claude plugin install rf@fab7 --scope user"
            ],
            "behind: taken out, then added at the release"
        );
        assert!(moved[..3].iter().all(|s| s.may_fail) && !moved[3].may_fail, "its install says");
        assert_eq!(
            lines(&steps(
                &harness("codex"),
                Readiness::Ready,
                Some("0.1.2"),
                Some("0.1.3"),
                Some("v0.8.0")
            ))[2],
            "codex plugin marketplace add fab7hq/fab7 --ref v0.8.0"
        );
        assert_eq!(
            lines(&steps(
                &harness("grok"),
                Readiness::Ready,
                Some("0.1.2"),
                Some("0.1.3"),
                Some("v0.8.0")
            )),
            [
                "grok plugin uninstall rf",
                "grok plugin marketplace remove fab7",
                "grok plugin marketplace add fab7hq/fab7 --git-ref v0.8.0",
                "grok plugin install rf@fab7 --trust"
            ],
            "behind: taken out, then added at the release"
        );
        assert!(
            steps(&claude, Readiness::Ready, Some("0.1.3"), Some("0.1.3"), Some("v0.8.0"))
                .is_empty()
        );
        assert_eq!(
            lines(&steps(
                &harness("antigravity"),
                Readiness::Missing(Gap::Plugin),
                None,
                None,
                Some("v0.8.0")
            )),
            [
                "agy plugin uninstall rf",
                "agy plugin install https://github.com/fab7hq/fab7/tree/v0.8.0/products/ringframe/plugins/antigravity"
            ],
            "no marketplace to add: the repository, at the plugin's path"
        );
    }

    /// A row still being asked says so, offers nothing, and neither lights
    /// Updates nor opens the view by itself.
    #[test]
    fn a_row_being_asked_waits_quietly() {
        let r = checking(&harness("antigravity"));
        assert_eq!(
            (r.state.mark(), r.state.words().as_str(), r.state.next()),
            ("…", "checking", None)
        );
        let v = View { pending_release: true, rows: vec![r], ..View::default() };
        assert!(!v.needs_anything() && !v.wants_setting_up() && !v.proceeds());
    }

    /// A row reads its mark, its title and its state, and nothing else.
    #[test]
    fn a_row_reads_its_title_then_its_state() {
        let h = harness("antigravity");
        let r = row(&h, Some((Readiness::Ready, None)), None);
        assert_eq!(r.line(), format!("✓  {:<14}ready", h.title));
        let r = row(&h, Some((Readiness::Missing(Gap::Plugin), None)), None);
        assert!(r.line().ends_with(&format!("{:<14}not set up", h.title)), "{}", r.line());
    }

    /// A file that can add the marketplace but names no install is still set
    /// up from here: adding the marketplace is a step.
    #[test]
    fn a_marketplace_alone_is_a_step_to_offer() {
        let mut p = crate::harness::fixture::file("codex");
        p["plugin"]["install"] = serde_json::Value::Null;
        p["plugin"]["update"] = serde_json::Value::Null;
        let h = Harness::of("marketplace-only", &p).expect("a harness");
        let r = row(&h, Some((Readiness::Missing(Gap::Marketplace), None)), None);
        assert_eq!((r.state.clone(), r.state.next()), (State::NotSetUp, Some(Next::SetUp)));
        assert_eq!(steps(&h, Readiness::Missing(Gap::Marketplace), None, None, None).len(), 1);
        let r = row(&h, Some((Readiness::Missing(Gap::Plugin), None)), None);
        assert_eq!(r.state, State::CannotInstall, "no install, and the marketplace is there");

        p["args"] = serde_json::json!(["agent"]);
        let via = Harness::of("via", &p).expect("a harness");
        assert_eq!(
            lines(&steps(&via, Readiness::Missing(Gap::Marketplace), None, None, None)),
            [format!("{} agent plugin marketplace add fab7hq/fab7 --ref main", via.program)],
            "each step runs with the harness's args first"
        );
        assert!(
            !steps(&via, Readiness::Missing(Gap::Marketplace), None, None, None)[0].may_fail,
            "nothing after it"
        );
        let claude = harness("claude-code");
        let both = steps(&claude, Readiness::Missing(Gap::Marketplace), None, None, None);
        assert_eq!(
            both.iter().map(|s| s.may_fail).collect::<Vec<_>>(),
            [true, true, true, false],
            "an add that fails because the marketplace is there does not stop its install"
        );
    }

    #[test]
    fn each_row_says_what_it_needs_and_what_enter_does() {
        let claude = harness("claude-code");
        let r = row(&claude, None, None);
        assert_eq!((r.state.mark(), r.state.next()), ("✗", Some(Next::Locate)));
        let r = row(&claude, Some((Readiness::Missing(Gap::Plugin), None)), None);
        assert_eq!((r.state.clone(), r.state.next()), (State::NotSetUp, Some(Next::SetUp)));
        let r = row(&claude, Some((Readiness::Ready, Some("0.1.3".into()))), Some("0.1.3"));
        assert_eq!((r.state.words().as_str(), r.state.next()), ("ready · plugin 0.1.3", None));
        let r = row(&claude, Some((Readiness::Ready, Some("0.1.2".into()))), Some("0.1.3"));
        assert_eq!(
            (r.state.words().as_str(), r.state.next()),
            ("plugin 0.1.2 → 0.1.3", Some(Next::Update))
        );
        let mut bare = claude.clone();
        bare.install_plugin = None;
        bare.update_plugin = None;
        assert_eq!(
            row(&bare, Some((Readiness::Missing(Gap::Plugin), None)), None).state,
            State::CannotInstall
        );
        assert_eq!(
            row(&bare, Some((Readiness::Ready, Some("0.1.1".into()))), Some("0.1.3")).state,
            State::CannotInstall,
            "behind, with nothing that updates it"
        );
    }

    #[test]
    fn it_opens_by_itself_while_nothing_is_ready_and_lights_only_what_can_be_done() {
        let claude = harness("claude-code");
        let codex = harness("codex");
        let not_set = |h: &Harness| row(h, Some((Readiness::Missing(Gap::Plugin), None)), None);
        let mut v =
            View { rows: vec![not_set(&claude), row(&codex, None, None)], ..View::default() };
        assert!(v.wants_setting_up() && v.needs_anything());
        assert!(!v.proceeds(), "a harness is set up from its own row, not by Update all");
        v.rows[0] = row(&claude, Some((Readiness::Ready, None)), None);
        assert!(!v.wants_setting_up(), "one ready is enough");
        assert!(
            !v.needs_anything() && !v.proceeds(),
            "a harness not on this machine lights nothing"
        );
        v.configuration_behind = true;
        assert!(v.needs_anything() && v.proceeds());
    }

    #[test]
    fn a_view_is_up_to_date_only_when_both_releases_were_reached_and_nothing_is_behind() {
        let mut v = View {
            weft_latest: Some("0.2.1".into()),
            latest: Some("v0.2.0".into()),
            ..View::default()
        };
        assert!(v.up_to_date());
        for change in [
            |v: &mut View| v.weft_behind = true,
            |v: &mut View| v.weft_waiting = true,
            |v: &mut View| v.configuration_behind = true,
            |v: &mut View| v.weft_latest = None,
            |v: &mut View| v.latest = None,
            |v: &mut View| v.pending_release = true,
        ] {
            let mut other = v.clone();
            change(&mut other);
            assert!(!other.up_to_date(), "{other:?}");
        }
        v.rows.push(Row {
            name: "c".into(),
            title: "C".into(),
            program: "c".into(),
            state: State::Behind { have: "0.1.0".into(), latest: "0.2.0".into() },
            version: None,
            accounts: None,
        });
        assert!(!v.up_to_date());
    }

    #[test]
    fn a_new_agent_takes_the_account_used_last_that_can_start() {
        let account =
            |id: &str, state| Account { id: id.into(), name: id.into(), email: None, state };
        let ready = || State::Ready { version: None };
        let all = vec![
            account("out", State::SignedOut),
            account("home", ready()),
            account("work", ready()),
        ];
        let mut view =
            View { rows: vec![checking(&harness("codex")).over(all)], ..View::default() };
        let picked = |v: &View| v.picked("/p", "codex").map(|a| a.id.clone());
        assert_eq!(picked(&view).as_deref(), Some("home"));
        for (last, takes) in [("work", "work"), ("out", "home"), ("gone", "home")] {
            view.last = [("/p".into(), [("codex".into(), last.into())].into())].into();
            assert_eq!(picked(&view).as_deref(), Some(takes));
        }
        assert_eq!(view.picked("/p", "grok"), None);
    }
}
