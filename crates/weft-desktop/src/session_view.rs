//! An agent that runs with no terminal: what its conversation ends with, and
//! the foot under the panes. The foot is its Eval line and message field, its
//! app's own terminal in place of both, or Resume.

use std::path::Path;

use weft_core::eval_line::EvalLine;
use weft_core::queue::{Message, State};
use weft_core::session::{Named, Runs, Session, What};
use weft_core::steps::{STEPS, Step};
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

pub struct Foot<'a> {
    pub project: &'a Path,
    /// What the project is called.
    pub name: &'a str,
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

/// What the message field shows of speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speech {
    Ready,
    /// Another message's last words are still to come.
    Busy,
    Listening,
    /// The person has stopped, and the last words are still to come.
    Reading,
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

/// What an id of the app's is called.
fn called<'a>(all: &'a [Named], id: &'a str) -> &'a str {
    all.iter().find(|n| n.id == id).map_or(id, |n| n.name.as_str())
}

/// The message field: one box with a file, the words, the model with its
/// effort, and one button. One line at rest; the words take the width once
/// they need it, and always in a narrow pane.
fn composer(f: &Foot) -> Element {
    let s = f.session;
    // Its question is answered first: until then its field takes nothing, and
    // its turn can be stopped.
    let asks = !s.asks.is_empty();
    let to = match f.coach_of {
        Some(team) => format!("{team} · {}", word("team.coach_name")),
        None => format!("{} · {}", f.name, s.called()),
    };
    let model = called(&s.models, &s.model);
    let effort = s.effort.as_deref().filter(|_| !s.efforts.is_empty());
    let effort = effort.map(|e| called(&s.efforts, e));
    let filled = weft_core::uses::filled(s).map(|n| fill("uses.percent", &[("n", &n.to_string())]));
    let open = f.menu == Some(FootMenu::Model);
    let ink = |rest| if open { palette::BLUE_BORDER } else { rest };
    let small = |said: String| div().shrink_0().color(ink(palette::MUTED)).text(said);
    let shows = !model.is_empty() || filled.is_some();
    let picks = div().flex_row().style("min-width", "0").style("padding-right", "6px").children(
        shows.then(|| {
            let el = div()
                .layer("Model")
                .aria_label(word("composer.panel"))
                .h(34)
                .flex_row()
                .items_center()
                .gap(8)
                .pad(0, 7)
                .font_size(13)
                .style("min-width", "0")
                .style("max-width", "294px")
                .style("white-space", "nowrap")
                .child(crate::tree_view::line(model).color(ink(palette::TEXT)))
                .children(effort.map(|e| small(e.to_string())))
                .children(filled.map(small));
            let el = if open { el.bg(palette::SELECTED_BG) } else { el };
            // An app that says no more has its model by name, not to be changed.
            let more = !s.models.is_empty()
                || (s.effort.is_some() && s.efforts.len() > 1)
                || !weft_core::uses::uses(s, f.now, f.zone).is_empty();
            match more && f.connected && !asks {
                true => el.role("button").on_click(f.does(SessionAct::Menu(FootMenu::Model))),
                false => el,
            }
        }),
    );

    let works = s.turn == Some(true) && !s.needs_you();
    let empty = f.draft.trim().is_empty() && f.added.is_empty();
    let ready = f.added.iter().all(|a| a.file.is_some());
    // What is said is read before it goes; a turn that runs can still be
    // stopped once the person has.
    let speaks = matches!(f.speech, Some(Speech::Listening | Speech::Reading));
    let send = match (asks || (works && empty && !speaks)) && f.connected {
        true => running(word("session.stop_turn"), f.does(SessionAct::Stop)),
        false => {
            let ink = (palette::CANVAS, palette::BLUE, palette::BLUE_BORDER);
            let act = (f.connected && ready && !asks && !speaks).then_some(PaneAct::SendMessage);
            off_unless(key(Icon::Play, word("composer.send"), ink), act)
        }
    };
    let ring_open = f.menu == Some(FootMenu::Ring);
    let ring_name = word(if ring_open { "steps.close" } else { "steps.title" });
    let ring_key = div()
        .layer("steps")
        .role("button")
        .aria_label(ring_name)
        .w(34)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .child(if ring_open { icon(Icon::Close, palette::MUTED) } else { small_ring(f.step) });
    let ring_key = off_unless(ring_key, (!asks).then(|| f.does(SessionAct::Menu(FootMenu::Ring))));
    let picked = f.step.map(|s| {
        div()
            .layer("step picked")
            .shrink_0()
            .style("padding", "0 6px 0 2px")
            .font_size(13)
            .font_weight(500)
            .color(step_colour(s))
            .text(s.name())
    });
    let add = div()
        .layer("attach a file")
        .role("button")
        .aria_label(word("composer.add"))
        .w(34)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon(Icon::Add, palette::TEXT));
    let add = off_unless(add, (!asks).then_some(PaneAct::AttachFile));
    let picks = if asks { picks.style("opacity", "0.45") } else { picks };
    let first = say("composer.answer_first", &s.harness);

    // At about 7.6 px a letter, whether the words fit beside the rest.
    let letters = |t: &str| t.chars().count() as f32 * 7.6;
    let step = f.step.map_or(0.0, |s| letters(s.name()) + 8.0);
    let speech = if f.speech.is_some() { 38.0 } else { 0.0 };
    let beside = f.width - 40.0 - 68.0 - 42.0 - 60.0 - step - speech;
    let room = beside - letters(model).min(230.0) - letters(effort.unwrap_or_default());
    let tall = speaks
        || f.coach_of.is_some()
        || room < 260.0
        || f.draft.contains('\n')
        || letters(f.draft) > room;
    let field = match asks {
        true => div()
            .layer("message field off")
            .color(palette::MUTED)
            .text(if f.draft.is_empty() { first.clone() } else { f.draft.to_string() }),
        false => input_el(Focus::Message)
            .placeholder(fill("composer.placeholder", &[("to", &to)]))
            .color(palette::TEXT)
            .text(f.draft.to_string()),
    };
    let field = field.self_stretch().font_size(14).style("line-height", "20px");
    // A draft stays in the field: why it cannot go is said beside the button.
    let told = (asks && !f.draft.is_empty()).then(|| {
        let el = div().layer("answer first").shrink_0().style("padding-right", "6px");
        el.font_size(13).color(palette::MUTED).text(first)
    });

    let mut body = div()
        .layer("composer")
        .style("position", "relative")
        .flex_col()
        .pad(5, 5)
        .bg(palette::SURFACE)
        .border(match f.step {
            Some(step) => step_colour(step),
            None if f.typing || speaks => palette::BLUE_BORDER,
            None => palette::LINE_HOVER,
        })
        .panel_corners()
        .children((!f.added.is_empty()).then(|| added(f)));
    let left = div().shrink_0().flex_row().items_center().child(ring_key).children(picked);
    let row = div().self_stretch().flex_row().items_center().gap(4).child(left.child(add));
    let mic = f.speech.filter(|_| f.connected || speaks).map(|s| microphone(f, s, asks));
    body = if tall {
        let words = div().self_stretch().flex_col().style("padding", "7px 9px 8px");
        body.child(words.child(field))
            .child(row.child(div().flex_1()).child(told.unwrap_or(picks)).children(mic).child(send))
    } else {
        let words = div().flex_1().flex_col().style("min-width", "0").pad(0, 6);
        let row = row.child(words.child(field)).child(told.unwrap_or(picks).shrink_0());
        body.child(row.children(mic).child(send))
    };
    body = body.children(f.files.clone().filter(|_| !asks));
    body = match f.menu.filter(|_| !asks) {
        Some(FootMenu::Model) => body.child(model_panel(f)),
        Some(FootMenu::Ring) => body.child(ring(f)),
        Some(FootMenu::NoMic) => body.children(f.no_mic.map(no_mic)),
        _ => body,
    };
    column(div().flex_col().style("padding", "6px 0 14px").child(body))
}

/// The microphone, and while the person speaks a wave in its place: a press
/// on it ends what they say.
fn microphone(f: &Foot, speech: Speech, asks: bool) -> Element {
    if !matches!(speech, Speech::Listening | Speech::Reading) {
        let open = f.menu == Some(FootMenu::NoMic);
        let ink = if open { palette::BLUE_BORDER } else { palette::TEXT };
        let el = div()
            .layer("speak")
            .role("button")
            .aria_label(word("voice.speak"))
            .w(34)
            .h(34)
            .shrink_0()
            .flex_row()
            .items_center()
            .justify_center()
            .child(icon(Icon::Mic, ink));
        let speaks = speech == Speech::Ready && !asks;
        return off_unless(el, speaks.then(|| f.does(SessionAct::Speak)));
    }
    // How far into its rise and fall each bar starts, in hundredths of a second.
    const BARS: [u32; 11] = [90, 30, 130, 60, 180, 110, 10, 150, 70, 200, 40];
    let listens = speech == Speech::Listening;
    let bars = BARS.iter().map(|at| {
        let bar = div().w(2).shrink_0().bg(palette::BLUE_BORDER).style("border-radius", "1px");
        match listens {
            true => bar.h(24).style("animation", format!("wave {at}")),
            false => bar.h(12),
        }
    });
    let el = div()
        .layer("wave")
        .role("button")
        .aria_label(word("voice.stop"))
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .gap(3)
        .pad(0, 9)
        .children(bars);
    off_unless(el, listens.then(|| f.does(SessionAct::Speak)))
}

/// Why the microphone hears nothing, over the field, and where the person
/// allows it.
fn no_mic(why: No) -> Element {
    let said = word(match why {
        No::NotAllowed => "voice.not_allowed",
        No::Gone => "voice.none",
    });
    let allow = (why == No::NotAllowed).then(|| {
        let open = word("voice.open_settings");
        button("btn Open settings", open, WindowAct::MicSettings, Tone::Plain, Size::Row)
    });
    let panel = div()
        .layer("no microphone")
        .w(350)
        .flex_row()
        .items_center()
        .gap(10)
        .style("padding", "10px 10px 10px 14px")
        .bg(palette::SURFACE)
        .border(palette::LINE_HOVER)
        .panel_corners()
        .child(div().flex_1().font_size(14).style("line-height", "20px").text(said))
        .children(allow);
    div()
        .style("position", "absolute")
        .style("bottom", "100%")
        .style("right", "52px")
        .style("padding-bottom", "8px")
        .child(panel)
}

/// What was added to the message, over its words: faint until it is ready.
fn added(f: &Foot) -> Element {
    let chip = |a: &Added| {
        let sign = match a.shown.clone() {
            Some(photo) => photo_el(photo).w(44).h(30).shrink_0(),
            None => icon(Icon::File, palette::TEXT),
        };
        let name = div()
            .style("min-width", "0")
            .style("max-width", "240px")
            .style("white-space", "nowrap")
            .style("overflow", "hidden")
            .style("text-overflow", "ellipsis")
            .font_size(13)
            .text(a.name.clone());
        let off = crate::ui::icon_only(
            format!("take off {}", a.name),
            Icon::Close,
            &fill("composer.remove", &[("name", &a.name)]),
        );
        let faint = if a.file.is_some() { "1" } else { ".45" };
        let what = div().flex_row().items_center().gap(8).style("min-width", "0");
        div()
            .layer("added file")
            .h(40)
            .flex_row()
            .items_center()
            .gap(8)
            .style("min-width", "0")
            .style("padding", "0 2px 0 6px")
            .bg(palette::CANVAS)
            .border(palette::LINE)
            .child(what.style("opacity", faint).child(sign).child(name))
            .child(off.role("button").on_click(f.does(SessionAct::TakeOff(a.id))))
    };
    div()
        .layer("added files")
        .self_stretch()
        .flex_row()
        .style("flex-wrap", "wrap")
        .gap(6)
        .style("padding", "3px 3px 7px")
        .children(f.added.iter().map(chip))
}

/// A step's colour: its part of the ring, and what is sent with it.
pub fn step_colour(step: Step) -> &'static str {
    palette::STEPS[place(step)]
}

fn place(step: Step) -> usize {
    STEPS.iter().position(|s| *s == step).unwrap_or_default()
}

/// A point of a circle about `c`, at an angle from its right, clockwise.
fn point(c: f32, r: f32, degrees: f32) -> String {
    let (sin, cos) = degrees.to_radians().sin_cos();
    format!("{:.2} {:.2}", c + r * cos, c + r * sin)
}

/// The ring as its button has it: four arcs, the one picked in its colour.
fn small_ring(picked: Option<Step>) -> Element {
    let arcs = STEPS.iter().enumerate().map(|(i, step)| {
        let turn = 90.0 * i as f32;
        let (from, to) = (point(11.0, 7.6, turn - 122.0), point(11.0, 7.6, turn - 58.0));
        let (ink, faint) = match picked {
            Some(p) if p == *step => (step_colour(p), "1"),
            Some(_) => (palette::MUTED, ".4"),
            None => (palette::MUTED, "1"),
        };
        format!(r#"<path d="M{from}A7.6 7.6 0 0 1 {to}" stroke="{ink}" stroke-opacity="{faint}"/>"#)
    });
    let arcs: String = arcs.collect();
    svg_el(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22" fill="none" stroke-width="4">{arcs}</svg>"#
    ))
    .w(22)
    .h(22)
    .shrink_0()
}

/// The ring over the field's button: a part for each step with its sign, and
/// the name of the one picked in its middle.
fn ring(f: &Foot) -> Element {
    const SIGNS: [&str; 4] = [
        r#"<path d="M8 1.8a4.3 4.3 0 0 0-2.4 7.9V11h4.800V9.7A4.3 4.3 0 0 0 8 1.8zM6.2 13.6h3.6"/>"#,
        r#"<path d="M3 4h1M3 8h1M3 12h1M6.5 4H13M6.5 8H13M6.5 12H10.5"/>"#,
        r#"<path d="M1.5 8c2.2-2.6 4.3-3.6 6.5-3.6S12.3 5.4 14.5 8c-2.2 2.6-4.3 3.6-6.5 3.6S3.7 10.600 1.5 8zM5.5 8h5"/>"#,
        r#"<circle cx="7" cy="7" r="4.3"/><path d="M10.2 10.2L13.7 13.7"/>"#,
    ];
    let part = |(i, step): (usize, &Step)| {
        let (from, to) = (90.0 * i as f32 - 135.0, 90.0 * i as f32 - 45.0);
        // Between two parts, as wide at their inner edge as at their outer.
        let gap = |r: f32| (1.6 / r).to_degrees();
        let (outer, inner) = (gap(78.0), gap(41.0));
        let edge = format!(
            "M{}A78 78 0 0 1 {}L{}A41 41 0 0 0 {}Z",
            point(82.0, 78.0, from + outer),
            point(82.0, 78.0, to - outer),
            point(82.0, 41.0, to - inner),
            point(82.0, 41.0, from + inner),
        );
        let turn = (from + 45.0).to_radians();
        let (x, y) = (73.0 + 59.0 * turn.cos(), 73.0 + 59.0 * turn.sin());
        let colour = step_colour(*step);
        let (fill, ink) = match f.step == Some(*step) {
            true => ("1", palette::CANVAS),
            false => (".13", colour),
        };
        let sign = SIGNS[i];
        format!(
            r#"<path d="{edge}" fill="{colour}" fill-opacity="{fill}"/><g transform="translate({x:.1} {y:.1}) scale(1.125)" stroke="{ink}" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">{sign}</g>"#
        )
    };
    let parts: String = STEPS.iter().enumerate().map(part).collect();
    let (surface, line) = (palette::SURFACE, palette::LINE_HOVER);
    let drawn = svg_el(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="164" height="164" viewBox="0 0 164 164" fill="none"><circle cx="82" cy="82" r="81" fill="{surface}" stroke="{line}"/>{parts}</svg>"#
    ))
    .w(164)
    .h(164);
    // Where each part is pressed: left, top, width and height.
    const AT: [[u32; 4]; 4] =
        [[27, 0, 110, 41], [123, 27, 41, 110], [27, 123, 110, 41], [0, 27, 41, 110]];
    let keys = STEPS.iter().zip(AT).map(|(step, [x, y, w, h])| {
        div()
            .layer(format!("step {}", step.id()))
            .role("menuitemradio")
            .aria_label(step.name())
            .aria_selected(f.step == Some(*step))
            .on_click(f.does(SessionAct::Step(*step)))
            .style("position", "absolute")
            .style("left", format!("{x}px"))
            .style("top", format!("{y}px"))
            .w(w)
            .h(h)
    });
    let name = f.step.map(|s| {
        div()
            .layer("ring name")
            .style("position", "absolute")
            .style("left", "41px")
            .style("top", "73px")
            .w(82)
            .flex_row()
            .justify_center()
            .font_size(12)
            .font_weight(500)
            .style("line-height", "18px")
            .text(s.name())
    });
    div()
        .style("position", "absolute")
        .style("bottom", "100%")
        .style("left", "0px")
        .style("padding-bottom", "8px")
        .child(
            div()
                .layer("ring")
                .role("menu")
                .aria_label(word("steps.title"))
                .style("position", "relative")
                .w(164)
                .h(164)
                .child(drawn)
                .children(name)
                .children(keys),
        )
}

/// Over the field: the app's own models, the model's efforts, and what is
/// used. A part its app does not tell is left out.
fn model_panel(f: &Foot) -> Element {
    let s = f.session;
    let heading = |said: String, first: bool| {
        let el = div()
            .self_stretch()
            .shrink_0()
            .style("padding", "10px 12px 4px 12px")
            .font_mono()
            .font_size(11)
            .font_weight(600)
            .color(palette::DIM)
            .text(said.to_uppercase());
        if first { el } else { el.border_top(palette::LINE) }
    };
    let rows = s.models.iter().map(|n| PickRow {
        name: n.name.clone(),
        note: String::new(),
        picked: n.id == s.model,
        act: Some(f.does(SessionAct::Model(n.id.clone())).into()),
    });
    let mut parts = Vec::new();
    if !s.models.is_empty() {
        parts.push(heading(say("composer.models", &s.harness), true));
        parts.push(pick_rows(rows.collect()).layer("models").style("max-height", "240px"));
    }
    if s.effort.is_some() && s.efforts.len() > 1 {
        parts.push(heading(word("composer.effort").into(), parts.is_empty()));
        parts.push(efforts(f));
    }
    let uses = weft_core::uses::uses(s, f.now, f.zone);
    if !uses.is_empty() {
        parts.push(heading(word("composer.context").into(), parts.is_empty()));
        parts.extend(uses.iter().map(used));
    }
    let panel = div()
        .layer("model panel")
        .w(PANEL)
        .flex_col()
        .style("padding", "4px 0 12px 0")
        .bg(palette::SURFACE)
        .border(palette::BLUE_BORDER)
        .panel_corners()
        .children(parts);
    div()
        .style("position", "absolute")
        .style("bottom", "100%")
        .style("right", "52px")
        .style("padding-bottom", "8px")
        .child(panel)
}

/// How wide the panel is, and a line in it.
const PANEL: u32 = 300;
const LINE: u32 = PANEL - 2 - 2 * 12;

/// A slider with the model's own levels, the least first as its app lists
/// them: it moves as it is dragged and the level is picked as it is let go.
fn efforts(f: &Foot) -> Element {
    const KNOB: u32 = 16;
    let s = f.session;
    let last = s.efforts.len() - 1;
    let now = s.efforts.iter().position(|e| Some(e.id.as_str()) == s.effort.as_deref());
    let at = f.level.or(now).map(|at| at.min(last));
    let knob = at.map(|at| (LINE - KNOB) * at as u32 / last as u32);
    let bar = |x: u32, w: u32, colour| {
        let el = div().style("position", "absolute").style("left", format!("{x}px"));
        el.style("top", "4px").w(w).h(8).bg(colour).style("border-radius", "4px")
    };
    let track = div()
        .self_stretch()
        .h(KNOB)
        .style("position", "relative")
        .child(bar(0, LINE, palette::LINE_HOVER))
        .children(knob.map(|x| bar(0, x + KNOB / 2, palette::BLUE_BORDER)))
        .children(knob.map(|x| {
            let el = div().style("position", "absolute").style("left", format!("{x}px"));
            el.style("top", "0px")
                .w(KNOB)
                .h(KNOB)
                .bg(palette::BLUE_BORDER)
                .style("border-radius", "8px")
        }));
    // Where the names would run into each other, only the ends' and the one
    // picked are said.
    let long: usize = s.efforts.iter().map(|e| e.name.chars().count() + 2).sum();
    let named = |i: &usize| long <= 44 || *i == 0 || *i == last || Some(*i) == at;
    let names = (0..=last).filter(named).map(|i| {
        let name = crate::tree_view::line(&s.efforts[i].name).style("min-width", "0");
        match Some(i) == at {
            true => name.font_weight(600).color(palette::BLUE_BORDER),
            false => name.color(palette::MUTED),
        }
    });
    // The keyboard goes from level to level.
    let wide = LINE as f32 / s.efforts.len() as f32;
    let levels = s.efforts.iter().enumerate().map(|(i, e)| {
        let el = level_el(f.does(SessionAct::Effort(e.id.clone())));
        el.layer(format!("effort {}", e.id))
            .role("menuitemradio")
            .aria_label(&e.name)
            .aria_selected(Some(i) == at)
            .style("position", "absolute")
            .style("left", format!("{:.0}px", wide * i as f32))
            .style("top", "0px")
            .w(wide as u32)
            .h(40)
    });
    div().self_stretch().shrink_0().style("padding", "6px 12px 10px 12px").child(
        slider_el()
            .layer("effort")
            .self_stretch()
            .h(40)
            .style("position", "relative")
            .flex_col()
            .gap(6)
            .child(track)
            .child(
                div()
                    .self_stretch()
                    .flex_row()
                    .justify_between()
                    .gap(8)
                    .font_size(12)
                    .style("line-height", "18px")
                    .children(names),
            )
            .children(levels),
    )
}

fn used(u: &weft_core::uses::Use) -> Element {
    let bar = |w: u32, colour| div().w(w).h(4).bg(colour).style("border-radius", "2px");
    let of = LINE * u32::from(u.percent) / 100;
    div()
        .layer(format!("used {}", u.name))
        .self_stretch()
        .shrink_0()
        .flex_col()
        .gap(5)
        .style("padding", "5px 12px")
        .font_size(13)
        .style("line-height", "17px")
        .child(
            div()
                .self_stretch()
                .flex_row()
                .justify_between()
                .gap(10)
                .child(crate::tree_view::line(&u.name).style("min-width", "0"))
                .child(div().shrink_0().color(palette::MUTED).text(&u.said)),
        )
        .child(
            div()
                .w(LINE)
                .h(4)
                .bg(palette::LINE)
                .style("border-radius", "2px")
                .child(bar(of, palette::BLUE_BORDER)),
        )
}

/// A message of the person's that is not with its agent, as its conversation
/// says it: the colour of its edge, and the line under its words with what can
/// be done with it.
pub fn not_with_agent(
    (project, connected): (&Path, bool),
    s: &Session,
    m: &Message,
) -> (&'static str, Element) {
    let (mark, state, ink, edge) = match m.state {
        State::Unconfirmed => ("?", "message.unconfirmed", palette::AMBER, palette::AMBER),
        State::NotSent => ("!", "message.not_sent", palette::RED, palette::RED),
        _ => ("○", "message.waiting", palette::TEXT, palette::BLUE_BORDER),
    };
    let act = |act: &'static str| {
        connected
            .then(|| session_act(project, s.pane, SessionAct::Message { id: m.id.clone(), act }))
    };
    // One sent now goes only where there is a session to take it.
    let again = act("send").filter(|_| s.runs == Runs::Headless);
    let send = || sign(Icon::Play, word("message.send_again"), again.clone());
    let first = match (m.state, m.team) {
        (State::Unconfirmed, _) | (State::NotSent, true) => Some(send()),
        // What a team wrote is not the person's to write on.
        (_, true) => None,
        _ => Some(sign(Icon::Edit, word("message.edit"), act("edit"))),
    };
    let said = div()
        .flex_1()
        .flex_row()
        .style("flex-wrap", "wrap")
        .style("min-width", "0")
        .gap(4)
        .font_size(13)
        .style("line-height", "18px")
        .child(span(format!("{mark} {}", word(state))).shrink_0().font_weight(600).color(ink))
        .child(div().style("min-width", "0").color(palette::MUTED).text(format!("· {}", s.why(m))));
    let line = div()
        .layer("message state")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(8)
        .child(said)
        .children(first)
        .child(sign(Icon::Bin, word("message.delete"), act("delete")));
    (edge, line)
}

/// What an agent needs of the person, as the last thing in its conversation:
/// amber says it waits, and since `when`.
pub fn render_request(
    (project, name): (&Path, &str),
    when: Option<String>,
    s: &Session,
    a: &Answering,
    focus: Focus,
) -> Option<Element> {
    if a.sent {
        return None;
    }
    let act = |act| session_act(project, s.pane, act);
    let h = &s.harness;
    let ask = s.asks.iter().find(|ask| a.need == Need::Ask(ask.id));
    let line = |t: String| div().font_size(14).style("line-height", "21px").text(t);
    let (title, mut body) = match a.need {
        Need::Trust => {
            let folder = code(&s.folder.display().to_string()).layer("request folder");
            (say("request.trust", h), vec![folder, line(say("request.in_terminal", h))])
        }
        Need::SignedOut => {
            (say("request.signed_out", h), vec![line(word("request.sign_in").into())])
        }
        Need::Hooks(n) | Need::Servers(n) => {
            let key = match (a.need, n) {
                (Need::Hooks(_), 1) => "request.hooks_one",
                (Need::Hooks(_), _) => "request.hooks",
                (_, 1) => "request.servers_one",
                _ => "request.servers",
            };
            let title = fill(key, &[("harness", h), ("n", &n.to_string())]);
            (title, vec![line(say("request.in_terminal", h))])
        }
        Need::Ask(_) => match &ask?.what {
            What::Permission { command: Some(command), folder, also, .. } => {
                let at = folder.as_deref().unwrap_or(name);
                let title = fill("request.run", &[("harness", h), ("project", at)]);
                let mut body = vec![code(command)];
                if !also.is_empty() {
                    let also = input_said(&serde_json::Value::Object(also.clone()));
                    body.push(code(&also).layer("request also"));
                }
                (title, body)
            }
            What::Permission { tool, input, .. } => {
                let with = [("harness", h.as_str()), ("tool", tool), ("project", name)];
                (fill("request.use", &with), vec![code(&input_said(input))])
            }
            What::Questions { questions } => match questions.as_slice() {
                [q] => (fill("request.asks", &[("harness", h), ("question", &q.text)]), Vec::new()),
                all => {
                    let n = all.len().to_string();
                    (fill("request.asks_many", &[("harness", h), ("n", &n)]), Vec::new())
                }
            },
        },
    };
    let command = ask.and_then(|ask| match &ask.what {
        What::Permission { command, .. } => command.as_deref(),
        What::Questions { .. } => None,
    });
    for (part, c) in ask.iter().flat_map(|ask| chooses(ask, h)).enumerate() {
        body.extend(c.text.clone().map(|t| line(t).font_weight(500)));
        if !c.options.is_empty() {
            let picked = &a.picked[part];
            let rows = c.options.iter().enumerate().map(|(o, (label, about))| {
                let choose = act(SessionAct::Choose { part, option: o, many: c.many });
                option((label, command), about, (picked.contains(&o), c.many)).on_click(choose)
            });
            body.push(crate::ui::row_list(rows.collect()).layer("request options").panel_corners());
        }
        let typing = focus == Focus::Request(part);
        body.push(
            textarea_el(Focus::Request(part))
                .layer("request own")
                .self_stretch()
                .pad(9, 12)
                .bg(palette::SURFACE)
                .border(if typing { palette::BLUE_BORDER } else { palette::LINE })
                .placeholder(c.own)
                .font_size(13)
                .color(palette::TEXT)
                .text(a.own[part].text().to_string()),
        );
    }
    let ready = ask.is_none() || a.answer(s).is_some();
    let mut go = button(
        "btn Proceed",
        word("request.proceed"),
        act(SessionAct::Proceed),
        Tone::Primary,
        Size::Sheet,
    );
    if !ready {
        go.action = None;
        go = go.style("opacity", "0.45");
    }
    let head = div()
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(10)
        .pad(9, 14)
        .bg(palette::AMBER_BG)
        .font_size(13)
        .color(palette::AMBER)
        .child(div().flex_1().text(title))
        .children(when.map(|w| span(w).shrink_0().font_mono().font_size(11).color(palette::DIM)));
    let acts = div().self_stretch().flex_row().gap(10).justify_end().child(go);
    Some(
        div()
            .layer("request")
            .self_stretch()
            .shrink_0()
            .flex_col()
            .bg(palette::SURFACE_ALT)
            .border(palette::AMBER_BORDER)
            .panel_corners()
            .style("overflow", "hidden")
            .child(head)
            .child(div().self_stretch().flex_col().gap(10).pad(12, 14).children(body).child(acts)),
    )
}

fn code(text: &str) -> Element {
    div()
        .layer("request command")
        .self_stretch()
        .pad(8, 10)
        .bg(palette::TERMINAL_BG)
        .border(palette::LINE)
        .font_mono()
        .font_size(12)
        .style("line-height", "18px")
        .style("white-space", "pre-wrap")
        .style("max-height", "240px")
        .style("overflow-y", "auto")
        .text(text.to_string())
}

/// What a tool was given: the words of it, without the braces.
fn input_said(input: &serde_json::Value) -> String {
    let said = |v: &serde_json::Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    match input.as_object() {
        Some(all) => {
            all.iter().map(|(k, v)| format!("{k}: {}", said(v))).collect::<Vec<_>>().join("\n")
        }
        None => said(input),
    }
}

/// One option to pick: a circle, or a square where many may be.
/// The command in its words is written as a command is.
fn option(
    (label, command): (&str, Option<&str>),
    about: &str,
    (on, many): (bool, bool),
) -> Element {
    let line = if on { palette::BLUE_BORDER } else { palette::LINE_HOVER };
    let mut mark = div()
        .w(14)
        .h(14)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .border(line)
        .style("border-radius", if many { "2px" } else { "7px" });
    if on {
        let dot = div().w(6).h(6).bg(palette::BLUE_BORDER);
        mark = mark.child(dot.style("border-radius", if many { "1px" } else { "3px" }));
    }
    let mono = command.and_then(|c| label.find(c).map(|at| at..at + c.len()));
    let mono = mono.map(|at| (at, Run { mono: true, ..Run::default() }));
    let mut said = div()
        .flex_1()
        .flex_row()
        .style("flex-wrap", "wrap")
        .style("gap", "12px")
        .style("min-width", "0")
        .child(rich(label, mono.into_iter().collect()).font_weight(if on { 600 } else { 500 }));
    if !about.is_empty() {
        said = said.child(div().color(palette::MUTED).text(about.to_string()));
    }
    let row = div()
        .layer(format!("option {label}"))
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(9, 12)
        .font_size(13)
        .child(mark)
        .child(said);
    if on { row.bg(palette::SELECTED_BG) } else { row }
}

/// What ended before the turn did, or a turn that ended on an error.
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
