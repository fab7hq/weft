//! An agent that runs with no terminal: what its conversation ends with, and
//! the foot under the panes. The foot is its Eval line and message field, its
//! app's own terminal in place of both, or Resume.

use std::path::Path;

use weft_core::eval_line::EvalLine;
use weft_core::queue::{Message, State};
use weft_core::session::{Named, Runs, Session, What};
use weft_core::steps::{STEPS, Step};
use weft_core::uses;
use weft_core::words::{fill, say, word};

use crate::action::{Focus, FootMenu, PaneAct, SessionAct, WindowAct};
use crate::added::Added;
use crate::daemon::ProjectClient;
use crate::gpui::{
    Element, Run, div, edge_bar, input_el, level_el, palette, photo_el, rich, slider_el, span,
    svg_el, terminal_el, textarea_el,
};
use crate::icons::{Icon, icon};
use crate::mic::No;
use crate::request::{Answering, Need, chooses};
use crate::ui::{PickRow, Size, Tone, button, pick_rows};

mod asked;
mod composer;

pub use asked::*;
pub use composer::*;
pub(crate) use composer::{group_name, used};

pub struct Foot<'a> {
    pub project: &'a Path,
    /// What the project is called.
    pub name: &'a str,
    /// What the agent is called, as on its tab.
    pub called: &'a str,
    /// What the session is about, once its app says.
    pub title: Option<&'a str>,
    pub session: &'a Session,
    /// Whether the machine is heard from: what is known is of before else.
    pub connected: bool,
    /// When it was last heard from, once it went.
    pub heard: Option<i64>,
    pub draft: &'a str,
    /// The step picked for it.
    pub step: Option<Step>,
    /// The files added to it.
    pub added: &'a [Added],
    pub typing: bool,
    /// The files the field's `@` word lists.
    pub files: Option<Element>,
    pub menu: Option<FootMenu>,
    /// The level the effort's slider is dragged over.
    pub level: Option<usize>,
    /// Its microphone, once a language or a service is set up.
    pub speech: Option<Speech>,
    /// Why the microphone hears nothing, under `FootMenu::NoMic`.
    pub no_mic: Option<No>,
    pub width: f32,
    /// How tall what opens over the field may be.
    pub above: u32,
    pub split: bool,
    /// The team whose coach it is: its page shows no Eval.
    pub coach_of: Option<&'a str>,
    /// It makes or changes a team: there is no Eval of it.
    pub making: bool,
    /// The Eval whose page this is under.
    pub on: Option<&'a str>,
    /// Its Eval was asked for and has not opened yet.
    pub opening: bool,
    pub now: i64,
    pub zone: i64,
}

impl Foot<'_> {
    fn does(&self, act: SessionAct) -> PaneAct {
        session_act(self.project, self.session.pane, act)
    }
}

pub fn session_act(project: &Path, pane: u32, act: SessionAct) -> PaneAct {
    PaneAct::Session { project: project.to_path_buf(), pane, act }
}

/// A button whose sign says it: its name is for a screen reader and under
/// the pointer. One that is off is faint, and does nothing.
fn sign(which: Icon, name: &str, act: Option<PaneAct>) -> Element {
    let ink = if act.is_some() { palette::TEXT } else { palette::DIM };
    let el = div()
        .layer(name)
        .role("button")
        .aria_label(name)
        .w(34)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(icon(which, ink));
    match act {
        Some(act) => el.on_click(act),
        None => el.style("opacity", "0.45"),
    }
}

/// A button that starts work, 42 by 34 px: ▶, or the circle that runs with
/// the square that stops it.
fn key(which: Icon, name: &str, (ink, bg, line): (&str, &str, &str)) -> Element {
    div()
        .layer(name)
        .role("button")
        .aria_label(name)
        .w(42)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .bg(bg)
        .border(line)
        .child(icon(which, ink))
}

fn running(name: &str, act: PaneAct) -> Element {
    key(Icon::Running, name, (palette::TEAL, palette::TEAL_BG, palette::TEAL)).on_click(act)
}

fn off_unless(el: Element, act: Option<PaneAct>) -> Element {
    match act {
        Some(act) => el.on_click(act),
        None => el.style("opacity", "0.45"),
    }
}

/// A row as wide as the conversation: the pane's, but its edges.
fn column(child: Element) -> Element {
    div()
        .self_stretch()
        .shrink_0()
        .flex_col()
        .items_center()
        .pad(0, 20)
        .bg(palette::SURFACE_ALT)
        .child(child.self_stretch())
}

/// What sits under the panes for the agent in front.
pub fn render_foot(f: Foot) -> Option<Element> {
    let s = f.session;
    Some(match s.runs {
        Runs::Ended | Runs::Closed => resume_foot(f.does(SessionAct::Resume)),
        Runs::Opening | Runs::Terminal => terminal(&f),
        // Its app asks before anything else can be said to it.
        Runs::Untrusted => return None,
        _ if s.signed_out => return None,
        Runs::Starting | Runs::Headless => {
            let foot = div()
                .layer("session foot")
                .takes_files(f.project, s.pane)
                .self_stretch()
                .shrink_0()
                .flex_col()
                .style("position", "relative")
                .style("padding", "1px 0 0")
                .bg(palette::SURFACE_ALT)
                // A border would be drawn over the menus that open from here.
                .child(edge_bar("top", 1, palette::LINE));
            let line = (f.coach_of.is_none() && !f.making).then(|| eval_line(&f));
            let foot = foot.children(f.heard.map(|at| heard(at, f.zone)));
            foot.children(line).child(composer(&f))
        }
    })
}

/// What is shown is of before, while the machine is not heard from.
fn heard(at: i64, zone: i64) -> Element {
    let at = crate::tree_view::clock(at, zone);
    column(
        div()
            .layer("last heard")
            .flex_col()
            .pad(8, 0)
            .font_size(13)
            .child(div().text(fill("session.heard", &[("at", &at)])))
            .child(div().font_size(12).color(palette::MUTED).text(word("session.heard_what"))),
    )
    .border_bottom(palette::LINE)
}

/// A session that does not run: Resume, and nothing else.
pub fn resume_foot(does: impl Into<crate::action::Action>) -> Element {
    div()
        .layer("resume foot")
        .self_stretch()
        .shrink_0()
        .flex_row()
        .justify_center()
        .pad(14, 12)
        .bg(palette::SURFACE_ALT)
        .border_top(palette::LINE)
        .child(
            button("btn Resume", word("session.resume"), does, Tone::Primary, Size::Sheet)
                .style("min-width", "140px")
                .style("text-align", "center"),
        )
}

/// The app's own terminal on the session, in place of the line and the field.
fn terminal(f: &Foot) -> Element {
    let named = (f.session.harness.clone(), f.title.unwrap_or(f.name).to_string());
    docked_terminal(if f.split { 270 } else { 292 }, named, (f.project, f.session.pane))
        .layer("agent terminal")
}

/// A terminal at the foot of what it belongs to: what runs in it, and where.
pub(crate) fn docked_terminal(
    high: u32,
    (runs, at): (String, String),
    (project, pane): (&Path, u32),
) -> Element {
    div()
        .layer("docked terminal")
        .self_stretch()
        .shrink_0()
        .h(high)
        .flex_col()
        .bg(palette::TERMINAL_BG)
        .border_top(palette::LINE_HOVER)
        .child(
            div()
                .layer("terminal head")
                .self_stretch()
                .shrink_0()
                .h(30)
                .flex_row()
                .items_center()
                .gap(14)
                .pad(0, 14)
                .bg(palette::SURFACE_ALT)
                .border_bottom(palette::LINE)
                .font_size(12)
                .child(span(runs).font_weight(600))
                .child(span(at).font_mono().font_size(11).color(palette::DIM)),
        )
        .child(
            div()
                .layer("terminal at rest")
                .self_stretch()
                .flex_1()
                .flex_col()
                .pad(10, 14)
                .style("min-height", "0")
                .style("overflow", "hidden")
                .child(terminal_el(project, pane).layer("terminal").self_stretch().flex_1()),
        )
}

/// What the line of a session's Eval says, and what it opens and starts.
fn eval_line(f: &Foot) -> Element {
    let s = f.session;
    let line = s.eval.as_ref().filter(|_| f.connected);
    let said = match (line, f.on) {
        _ if f.opening => word("wait.opening_eval").to_string(),
        (None, _) => word("evline.unknown").to_string(),
        (Some(l), Some(on)) => l.said_on(on, &s.harness, f.now, f.zone),
        (Some(l), None) => l.said(&s.harness, f.now, f.zone),
    };
    let mut text = div()
        .layer("eval line said")
        .flex_1()
        .flex_row()
        .items_baseline()
        .gap(10)
        .style("min-width", "0")
        .font_size(13)
        .child(span(word("evline.eval")).shrink_0().font_weight(500).color(palette::TEXT))
        .child(
            span(said)
                .layer("eval line state")
                .color(palette::MUTED)
                .style("white-space", "nowrap")
                .style("overflow", "hidden")
                .style("text-overflow", "ellipsis"),
        );
    let opens = line.and_then(EvalLine::eval).filter(|e| !f.opening && f.on != Some(e));
    if let Some(eval) = opens {
        text = text
            .child(span("›").shrink_0().color(palette::BLUE_BORDER))
            .on_click(f.does(SessionAct::OpenEval(eval.to_string())));
    }
    let start = match line {
        Some(EvalLine::Reading { eval, .. }) => {
            running(word("evline.stop"), f.does(SessionAct::StopEval(eval.clone())))
        }
        _ => {
            let act = line.filter(|l| l.ready() && !f.opening).map(|_| f.does(SessionAct::Eval));
            let ink = (palette::BLUE_BORDER, palette::SURFACE_ALT, palette::LINE);
            off_unless(key(Icon::Play, word("evline.eval"), ink), act)
        }
    };
    let row = div()
        .layer("eval line")
        .flex_row()
        .items_center()
        .gap(12)
        .style("padding", "10px 6px 4px 1px")
        .child(text)
        .child(start);
    column(row)
}

/// The line under its last message while it starts, works or asks: what
/// its own events say it does, its tool in bold and what the tool was given
/// as code, and the seconds so far from 3 s on. `now` in milliseconds.
pub fn render_now(s: &Session, now: i64) -> Option<Element> {
    let line = s.now(&s.harness)?;
    let (mark, colour) = match line.mark {
        weft_core::session::Mark::Needs => ("■", palette::AMBER),
        _ => ("●", palette::TEAL),
    };
    let text_colour = if mark == "■" { palette::AMBER } else { palette::MUTED };
    let tool = match &s.doing {
        Some(weft_core::session::Doing::Tool { tool, .. }) => Some(tool.as_str()),
        _ => s.asks.first().and_then(|a| match &a.what {
            What::Permission { tool, .. } => Some(tool.as_str()),
            _ => None,
        }),
    };
    // The tool's name stands out of the words that say it.
    let runs = tool
        .filter(|_| line.code.is_some())
        .and_then(|t| line.said.rfind(t).map(|at| at..at + t.len()))
        .map(|range| {
            let bold =
                crate::gpui::Run { bold: true, color: Some(palette::TEXT), ..Default::default() };
            let bold = if mark == "■" { crate::gpui::Run { color: None, ..bold } } else { bold };
            vec![(range, bold)]
        })
        .unwrap_or_default();
    let seconds = line.since.map(|at| (now - at).max(0) / 1000).filter(|n| *n >= 3);
    Some(
        div()
            .layer("agent now")
            .self_stretch()
            .shrink_0()
            .flex_row()
            .items_center()
            .gap(8)
            .font_size(13)
            .color(text_colour)
            .child(div().shrink_0().color(colour).text(mark))
            .child(crate::gpui::rich(line.said, runs).shrink_0())
            .children(line.code.map(|c| {
                div()
                    .layer("agent now code")
                    .style("min-width", "0")
                    .style("overflow", "hidden")
                    .style("white-space", "nowrap")
                    .font_mono()
                    .font_size(12)
                    .text(c)
            }))
            .children(seconds.map(|n| {
                div()
                    .shrink_0()
                    .font_mono()
                    .font_size(12)
                    .color(palette::DIM)
                    .text(fill("session.now_seconds", &[("n", &n.to_string())]))
            })),
    )
}

/// What ended before the turn did, or a turn that ended on an error.
pub fn render_stopped(s: &Session, zone: i64) -> Option<Element> {
    let (title, what) = match s.stopped {
        Some(at) => {
            let at = crate::tree_view::clock(at, zone);
            let what = fill("session.stopped_what", &[("at", &at)]);
            (say("session.stopped_turn", &s.harness), what)
        }
        None => (say("session.failed_turn", &s.harness), s.error.clone()?),
    };
    Some(
        div()
            .layer("agent stopped")
            .self_stretch()
            .shrink_0()
            .flex_col()
            .style("position", "relative")
            .style("padding", "8px 8px 8px 14px")
            .bg(palette::SURFACE_ALT)
            .border(palette::LINE)
            .font_size(13)
            .child(crate::gpui::edge_bar("left", 2, palette::RED))
            .child(div().color(palette::RED).text(title))
            .child(div().font_size(12).color(palette::MUTED).text(what)),
    )
}

/// What still runs in a session, with times of day as this Mac has them.
pub fn still(s: &Session, zone: i64) -> Option<(String, bool)> {
    s.still(|at| crate::tree_view::clock(at, zone))
}

/// Why its terminal does not open, or close, while no turn runs: what still
/// runs, which that would end.
pub fn terminal_waits(s: &Session, zone: i64) -> Option<String> {
    let runs = matches!(s.runs, Runs::Headless | Runs::Terminal);
    if !runs || s.turn == Some(true) || (s.runs == Runs::Headless && s.turn.is_none()) {
        return None;
    }
    let (said, one) = still(s, zone)?;
    let key = match (s.runs, one) {
        (Runs::Terminal, true) => "desktop.terminal.back_one",
        (Runs::Terminal, false) => "desktop.terminal.back_all",
        (_, true) => "desktop.terminal.one",
        (_, false) => "desktop.terminal.all",
    };
    Some(fill(key, &[("still", &said)]))
}

/// The terminal button, beside the layout's. Off for something that still
/// runs, it says what that is; pressed, it says so under it (`told`).
pub fn terminal_button(client: &ProjectClient, s: &Session, group: usize, told: bool) -> Element {
    let connected = client.is_connected();
    let open = matches!(s.runs, Runs::Opening | Runs::Terminal);
    // It opens and closes only while no turn runs, and opens once nothing does.
    let back = s.runs == Runs::Terminal && s.turn != Some(true) && s.running.is_empty();
    let may = s.may_open() || back;
    let act = (connected && may).then(|| session_act(&client.root, s.pane, SessionAct::Terminal));
    let waits = terminal_waits(s, client.zone);
    let plain = word("web.view.terminal");
    let name = waits.as_deref().filter(|_| !told).unwrap_or(plain);
    let el = sign(Icon::Terminal, name, act).layer("terminal button");
    let el = match waits {
        Some(_) => el.on_click(PaneAct::ToggleTerminalWaits(group)),
        None => el,
    };
    if open { el.bg(palette::SELECTED_BG).border(palette::BLUE_BORDER) } else { el }
}

#[cfg(test)]
mod now_tests {
    use weft_core::session::{Doing, Runs, Session};

    use super::render_now;

    #[test]
    fn the_line_under_its_messages_names_the_tool_its_input_and_the_seconds_from_three() {
        let tool = Doing::Tool { tool: "Bash".into(), arg: "cargo test -p login".into(), since: 0 };
        let s = Session {
            harness: "claude".into(),
            runs: Runs::Headless,
            turn: Some(true),
            doing: Some(tool),
            ..Default::default()
        };
        let line = render_now(&s, 12_400).unwrap();
        let said: Vec<String> = line.children.iter().map(|c| c.all_text()).collect();
        assert_eq!(said, ["●", "Running Bash", "cargo test -p login", "12 s"]);
        let early: Vec<String> =
            render_now(&s, 2_000).unwrap().children.iter().map(|c| c.all_text()).collect();
        assert_eq!(early, ["●", "Running Bash", "cargo test -p login"], "no seconds before 3 s");
        let resting = Session { turn: Some(false), ..s };
        assert!(render_now(&resting, 0).is_none(), "nothing while no turn runs");
    }
}
