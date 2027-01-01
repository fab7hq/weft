//! The sheets that take the workspace's place, one file per screen: a work's,
//! an Eval's, a Seal's and a session's Details, the Eval view, Updates and
//! Remote, a team, its coach, its runs to review and the agent that makes
//! one; the Ask docked under the panes; the panel beside a pane making a
//! team; and the `☰` menu.

mod coach;
mod coach_detail;
mod eval;
mod harnesses;
mod make_team;
mod making;
mod menu;
mod remote;
mod ringframe;
mod seal;
mod session;
mod settings;
mod start;
mod steps;
mod team;
mod team_agent;
mod team_work;
mod unit;
mod updates;
mod voice;
mod work;

use std::path::Path;

use weft_core::harness::Harnesses;
use weft_core::steps::Step;

use crate::app::{ActiveSheet, BottomBarState};
use crate::daemon::ProjectClient;
use crate::gpui::{Element, div, palette};
use crate::tree_view::Listed;

pub use harnesses::NEW_ACCOUNT;
pub use making::render_making;
pub use menu::{MenuProps, render_menu_popover};
pub use settings::days_of;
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
    /// The app's own login that runs, and its link's project.
    pub signing_in: Option<(&'a Path, &'a crate::daemon::PaneView)>,
    /// Whose login that is.
    pub signs_in: Option<&'a crate::daemon::Whose>,
    /// Why a new agent of a harness is not offered, as a words key.
    pub not_ready: &'a dyn Fn(&str) -> Option<&'static str>,
    pub harnesses: &'a Harnesses,
    pub bottom_bar: &'a BottomBarState,
    /// The tunnel picked in Remote, not yet used.
    pub remote_pick: Option<&'a str>,
    /// The words just copied, whose sign says so for a moment.
    pub copied: Option<&'a str>,
    /// The Details this one was opened from, by name.
    pub back: Option<&'a str>,
    /// The setting whose choices are open, by its dotted key, or `add`.
    pub choice: Option<&'a str>,
    /// The setting being typed, and its text.
    pub setting_editing: Option<&'a Vec<String>>,
    pub setting_text: &'a str,
    /// The step Settings shows, and the app its command is for.
    pub step: Step,
    pub step_app: Option<&'a str>,
    /// The setting of days that shows Custom, whatever its days.
    pub keep_custom: Option<&'a Vec<String>>,
    /// Each reader's model and effort are open in Settings › Eval.
    pub each_reader: bool,
    /// What Weft and the person's devices call this machine.
    pub machine: &'a str,
    /// Per-device Light / Dark / System theme preference.
    pub appearance: weft_core::state::Appearance,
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
    /// What stands over an Eval's page, and the foot of its session under it.
    pub eval_head: Option<&'a weft_core::eval_page::Head>,
    /// The Eval whose Seal has no Git note although one was asked for, and
    /// what to say of it.
    pub note_failed: Option<&'a (String, (String, String))>,
    pub foot: Option<Element>,
    /// What was said in the ended session shown.
    pub talk: Option<Element>,
    /// The file open beside a team's page.
    pub files: &'a crate::files::Files,
    /// The number the page's own file is held under.
    pub file_under: u32,
    /// Something stands over the sheet: a page beside it is hidden.
    pub covered: bool,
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

    /// The job that sets up or updates one account of an app.
    fn account_job(&self, app: &str, account: &str) -> Option<&crate::waiting::Progress> {
        self.machine_jobs.iter().copied().find(|p| {
            let on = &p.job.on;
            p.job.kind == "update"
                && on.harness.as_deref() == Some(app)
                && on.account.as_deref() == Some(account)
        })
    }

    /// The app's own login that runs is for this account.
    fn signs_in_to(&self, app: &str, account: &str) -> bool {
        let runs = self.signing_in.is_some_and(|(_, p)| p.harness == app);
        runs && self.signs_in.is_some_and(|w| *w == crate::daemon::Whose::Account(account.into()))
    }

    fn listed(&self, root: &Path) -> Option<&Listed> {
        self.projects.iter().find(|p| p.root == root)
    }
}

/// `‹` and the name of the page it goes back to, above what was opened.
pub fn back_line(layer: &str, name: &str, back: crate::action::SheetAct) -> Element {
    crate::gpui::div()
        .layer(layer)
        .on_click(back)
        .self_stretch()
        .pad(10, 20)
        .border_bottom(crate::gpui::palette::LINE)
        .font_size(13)
        .color(crate::gpui::palette::BLUE_BORDER)
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(format!("‹ {name}"))
}

/// The open sheet; a stage opened from other Details leads back to them.
pub fn render_sheet(props: &SheetProps) -> Element {
    let sheet = sheet_of(props);
    let leads_back = matches!(
        props.sheet,
        ActiveSheet::WorkDetail { .. }
            | ActiveSheet::SealDetail { .. }
            | ActiveSheet::SessionDetail { .. }
    );
    match props.back.filter(|_| leads_back) {
        Some(name) => crate::gpui::div()
            .flex_1()
            .self_stretch()
            .flex_col()
            .child(back_line("sheet back", name, crate::action::SheetAct::Back))
            .child(sheet),
        None => sheet,
    }
}

fn sheet_of(props: &SheetProps) -> Element {
    match props.sheet {
        ActiveSheet::Unit { project, unit } => unit::render(props, project, unit),
        ActiveSheet::WorkDetail { project, unit } => work::render(props, project, unit),
        ActiveSheet::EvalView { project, eval, at } => eval::render_view(props, project, eval, at),
        ActiveSheet::EvalOpening { project, unit, title } => {
            eval::render_opening(props, project, unit, title)
        }
        ActiveSheet::SealDetail { project, seal } => seal::render(props, project, seal),
        ActiveSheet::SessionDetail { project, session } => session::render(props, project, session),
        ActiveSheet::Updates => updates::render(props),
        ActiveSheet::Remote => remote::render(props),
        ActiveSheet::Start { project, harness, account } => {
            start::render(props, project, harness.as_deref(), account.as_deref())
        }
        ActiveSheet::Settings { tab } => settings::render(props, *tab),
        ActiveSheet::Team { project, weave } => team::render(props, project, weave),
        ActiveSheet::TeamWork { project, weave, item } => {
            team_work::render(props, project, weave, item)
        }
        ActiveSheet::TeamSettings { project, weave } => {
            team::render_settings(props, project, weave)
        }
        ActiveSheet::Coach { project, weave } => coach::render(props, project, weave),
        ActiveSheet::CoachWrong { project, weave, kind } => {
            coach_detail::render_wrong(props, project, weave, kind)
        }
        ActiveSheet::CoachChange { project, weave, id } => {
            coach_detail::render_change(props, project, weave, id)
        }
        ActiveSheet::TeamAgent { project, weave, agent } => {
            team_agent::render(props, project, weave, agent)
        }
        ActiveSheet::MakeTeam { project, change } => {
            make_team::render(props, project, change.as_deref())
        }
    }
}

/// The page with the file opened from it beside it, the divider
/// between.
fn with_file(props: &SheetProps, project: &Path, page: Element) -> Element {
    let Some(file) = props.files.of(project, props.file_under) else { return page };
    let width = props.files.width;
    let viewer = crate::gpui::viewer_el(file.id, props.covered)
        .layer("file page")
        .self_stretch()
        .flex_1()
        .style("min-width", "0");
    div()
        .layer("page with file")
        .self_stretch()
        .flex_1()
        .flex_row()
        .style("min-height", "0")
        .child(
            div()
                .layer("page beside")
                .self_stretch()
                .shrink_0()
                .flex_col()
                .style("width", format!("{width:.0}px"))
                .child(page),
        )
        .child(
            crate::gpui::divider_el(width)
                .layer("divider")
                .self_stretch()
                .shrink_0()
                .w(5)
                .bg(palette::LINE),
        )
        .child(viewer)
}
