//! The sheets that take the workspace's place, one file per screen: a work's,
//! an Eval's, a Seal's and a session's Details, the Eval view, Updates and
//! Remote, a team, its coach, its runs to review and the agent that makes
//! one; the Ask docked under the panes; the panel beside a pane making a
//! team; and the `☰` menu.

pub(crate) mod ask;
mod coach;
mod eval;
mod harnesses;
mod make_team;
mod making;
mod menu;
mod project;
mod remote;
mod review;
mod ringframe;
mod seal;
pub mod send_to;
mod session;
mod settings;
mod team;
mod unit;
mod updates;
mod work;

use std::path::Path;

use weft_core::harness::Harnesses;

use crate::app::{ActiveSheet, BottomBarState};
use crate::daemon::ProjectClient;
use crate::gpui::Element;
use crate::tree_view::Listed;

pub use making::render_making;
pub use menu::{MenuProps, render_menu_popover};
pub use ringframe::BASE as BASE_PRACTICE;
pub use updates::behind;

pub struct SheetProps<'a> {
    pub sheet: &'a ActiveSheet,
    pub projects: &'a [Listed],
    pub clients: &'a [ProjectClient],
    /// Weft's own link, which needs no project: the machine's settings
    /// with none open.
    pub own_link: Option<&'a ProjectClient>,
    /// What is installed, as the daemon last said.
    pub setup: Option<&'a weft_core::onboarding::View>,
    /// Why a new agent of a harness is not offered, as a words key.
    pub not_ready: &'a dyn Fn(&str) -> Option<&'static str>,
    pub harnesses: &'a Harnesses,
    pub bottom_bar: &'a BottomBarState,
    /// What the open Ask's field holds.
    pub ask_draft: &'a str,
    /// What the open Ask's sheet offers, and what the person picked of it.
    pub ask_sheet: Option<&'a serde_json::Value>,
    pub ask_choices: &'a ask::AskChoices,
    /// The words the open Ask's sheet was made for.
    pub ask_sheet_for: Option<&'a str>,
    /// Why RingFrame would not read the open Ask's sheet.
    pub ask_refused: Option<&'a str>,
    /// What the open Ask's sheet offers is still being read.
    pub ask_reading: bool,
    /// What Weft reads of the setup of the harness SEND TO picks.
    pub ask_warning: Option<&'a str>,
    /// The tunnel picked in Remote, not yet used.
    pub remote_pick: Option<&'a str>,
    /// The open Ask's SEND TO.
    pub send_to: Option<&'a send_to::SendTo>,
    /// The Details this one was opened from, by name.
    pub back: Option<&'a str>,
    /// The setting whose choices are open, by its dotted key, or `add`.
    pub choice: Option<&'a str>,
    /// The setting being typed, and its text.
    pub setting_editing: Option<&'a (Option<std::path::PathBuf>, Vec<String>)>,
    pub setting_text: &'a str,
    /// The RingFrame preview's `<host>|<route>|<task>`.
    pub preview: &'a str,
    /// The agent app open in Settings › Agent apps (empty: none).
    pub harness: &'a str,
    /// The practice whose rules Settings › Rules shows, by catalog.
    pub practice_shown: Option<&'a str>,
    /// Keep finished sessions shows Custom, whatever the days.
    pub keep_custom: bool,
    /// Advanced settings is on: every section shows its expert controls.
    pub advanced: bool,
    /// The practices whose every rule Settings › Rules shows, not the
    /// first few, by catalog.
    pub all_rules: &'a std::collections::HashSet<String>,
    /// The preview's text shown, not only what it keeps.
    pub preview_shown: bool,
    /// What Weft and the person's devices call this machine.
    pub machine: &'a str,
    /// What Updates is running, by its row, and since when.
    pub updating: Option<(String, std::time::Instant)>,
    /// Since when each harness's setup step has been running.
    pub running_since: &'a std::collections::HashMap<String, std::time::Instant>,
    /// An act for `weft remote` is asked and its view has not moved yet.
    pub remote_asked: bool,
    /// The machine's jobs, running or failed: Updates' and Remote's.
    pub machine_jobs: Vec<&'a crate::waiting::Progress>,
    /// What a team's screens hold besides the daemon's view.
    pub team: &'a crate::team_edit::TeamUi,
}

impl SheetProps<'_> {
    fn client(&self, root: &Path) -> Option<&ProjectClient> {
        self.clients.iter().find(|c| c.root == root)
    }

    /// Every daemon link, Weft's own last: what the machine's settings are
    /// read from, with or without a project open.
    fn links(&self) -> impl Iterator<Item = &ProjectClient> {
        self.clients.iter().chain(self.own_link)
    }

    /// The machine's job of `kind` on `harness`, running or failed.
    fn machine_job(&self, kind: &str, harness: Option<&str>) -> Option<&crate::waiting::Progress> {
        self.machine_jobs.iter().copied().find(|p| {
            p.job.kind == kind && (harness.is_none() || p.job.on.harness.as_deref() == harness)
        })
    }

    fn listed(&self, root: &Path) -> Option<&Listed> {
        self.projects.iter().find(|p| p.root == root)
    }
}

/// The open sheet; a stage opened from other Details leads back to them.
pub fn render_sheet(props: &SheetProps) -> Element {
    let sheet = sheet_of(props);
    let leads_back = matches!(
        props.sheet,
        ActiveSheet::WorkDetail { .. }
            | ActiveSheet::EvalDetail { .. }
            | ActiveSheet::SealDetail { .. }
            | ActiveSheet::SessionDetail { .. }
    );
    match props.back.filter(|_| leads_back) {
        Some(name) => crate::gpui::div()
            .flex_1()
            .self_stretch()
            .flex_col()
            .child(
                crate::gpui::div()
                    .layer("sheet back")
                    .on_click(crate::action::SheetAct::Back)
                    .self_stretch()
                    .pad(10, 20)
                    .border_bottom(crate::gpui::palette::LINE)
                    .font_size(13)
                    .color(crate::gpui::palette::BLUE_BORDER)
                    .text(format!("‹ {name}")),
            )
            .child(sheet),
        None => sheet,
    }
}

fn sheet_of(props: &SheetProps) -> Element {
    match props.sheet {
        ActiveSheet::Ask { follow_up_unit, .. } => ask::render(props, follow_up_unit.as_deref()),
        ActiveSheet::Unit { project, unit } => unit::render(props, project, unit),
        ActiveSheet::WorkDetail { project, unit } => work::render(props, project, unit),
        ActiveSheet::EvalDetail { project, eval } => eval::render_detail(props, project, eval),
        ActiveSheet::EvalView { project, eval, at } => eval::render_view(props, project, eval, at),
        ActiveSheet::SealDetail { project, seal } => seal::render(props, project, seal),
        ActiveSheet::SessionDetail { project, session } => session::render(props, project, session),
        ActiveSheet::Updates => updates::render(props),
        ActiveSheet::Remote => remote::render(props),
        ActiveSheet::Settings { tab } => settings::render(props, *tab),
        ActiveSheet::ProjectSettings { project } => project::render(props, project),
        ActiveSheet::Team { project, weave } => team::render(props, project, weave),
        ActiveSheet::TeamSettings { project, weave } => {
            team::render_settings(props, project, weave)
        }
        ActiveSheet::Coach { project, weave } => coach::render(props, project, weave),
        ActiveSheet::Review { project, weave, item } => {
            review::render(props, project, weave, item.as_deref())
        }
        ActiveSheet::MakeTeam { project, change } => {
            make_team::render(props, project, change.as_deref())
        }
    }
}
