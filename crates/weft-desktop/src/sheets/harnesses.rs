//! Settings › Agent apps: inspect, set up and tune, never add. Each harness
//! this Weft supports and how it stands, in plain words, with its act when it
//! needs one: find its program, set Weft's plugin up in it, or update the
//! plugin, each step shown as it runs. With Advanced settings on, one opens
//! in place: its version and the one Weft was verified with, where its
//! program is, how Weft asks it, and its own rules.

use weft_core::onboarding::{Next, State};
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{group, line_row, link};
use crate::action::SheetAct;
use crate::gpui::{Element, div, palette};
use crate::ui::{Size, Tone, button};

/// How an agent app stands, in the person's words: its mark, the chip's
/// colours, its word, what to do when it needs something, and whether it
/// needs the person.
struct Standing {
    mark: &'static str,
    tone: (&'static str, &'static str, &'static str),
    word: String,
    what: Option<&'static str>,
    needs: bool,
}

const OK: (&str, &str, &str) = (palette::TEAL, "#1f6f69", palette::TEAL_BG);
const WARN: (&str, &str, &str) = (palette::AMBER, palette::AMBER_BORDER, palette::AMBER_BG);
const NO: (&str, &str, &str) = (palette::MUTED, palette::LINE, "transparent");

fn standing(state: Option<&State>) -> Standing {
    let s = |mark, tone, w: &str, what, needs| Standing {
        mark,
        tone,
        word: word(w).to_string(),
        what,
        needs,
    };
    match state {
        Some(State::Ready { .. }) => s("✓", OK, "settings.apps.ready", None, false),
        Some(State::Behind { .. }) => {
            s("■", WARN, "settings.apps.update", Some("settings.apps.update_what"), true)
        }
        Some(State::SignedOut) => {
            s("■", WARN, "settings.apps.signed_out", Some("settings.apps.signed_out"), true)
        }
        Some(State::NotFound) => {
            s("□", NO, "settings.apps.missing", Some("settings.apps.missing_what"), false)
        }
        Some(State::NotSetUp | State::CannotInstall | State::Failed { .. }) => {
            s("■", WARN, "settings.apps.setup", Some("settings.apps.setup_what"), true)
        }
        Some(other) => Standing {
            mark: other.mark(),
            tone: NO,
            word: other.label().to_string(),
            what: None,
            needs: false,
        },
        None => Standing { mark: "?", tone: NO, word: String::new(), what: None, needs: false },
    }
}

fn state_of(props: &SheetProps, name: &str) -> Option<State> {
    props.setup?.rows.iter().find(|r| r.name == name).map(|r| r.state.clone())
}

/// How many agent apps need the person, as the list of sections says.
pub(super) fn needing(props: &SheetProps) -> usize {
    props.harnesses.iter().filter(|h| standing(state_of(props, &h.name).as_ref()).needs).count()
}

pub(super) fn render(props: &SheetProps) -> Element {
    let machine = [("machine", props.machine)];
    let mut body = div()
        .layer("harnesses")
        .self_stretch()
        .flex_col()
        .child(
            div()
                .font_size(13)
                .style("line-height", "19px")
                .style("padding", "4px 0 0")
                .color(palette::MUTED)
                .text(word("settings.apps_what")),
        )
        .child(group(word("settings.apps.on"), false, None));
    for h in props.harnesses.iter() {
        let state = state_of(props, &h.name);
        if props.signing_in.is_some_and(|(_, p)| p.harness == h.name) {
            body = body.child(signing_in(&h.title));
            continue;
        }
        // Its setup running, or its program being checked: shown as it goes.
        if let Some(working) = working(props, &h.name, &h.title, state.as_ref()) {
            body = body.child(working).children(failed(props, &h.name, state.as_ref()));
            continue;
        }
        let st = standing(state.as_ref());
        let open = props.advanced && props.harness == h.name;
        let version = props
            .setup
            .and_then(|v| v.rows.iter().find(|r| r.name == h.name))
            .and_then(|r| r.version.clone());
        let verified = h
            .conversation
            .as_ref()
            .map(|c| fill("desktop.harness.verified", &[("version", &c.verified)]));
        let said: Vec<String> = version.into_iter().chain(verified).collect();
        let mut title = div()
            .flex_row()
            .gap(8)
            .items_baseline()
            .child(div().font_size(16).text(h.title.clone()));
        if props.advanced && !said.is_empty() {
            title = title.child(
                div().font_mono().font_size(11).color(palette::MUTED).text(said.join(" · ")),
            );
        }
        let mut label = div().flex_1().flex_col().gap(2).style("min-width", "0px").child(title);
        if let Some(what) = st.what {
            label =
                label.child(div().font_size(13).color(palette::MUTED).text(fill(what, &machine)));
        }
        let (text, line, bg) = st.tone;
        // What it needs is in its line, and its button says what is done.
        let act = state.as_ref().and_then(|s| act(props, &h.name, s));
        let chip = !(st.word.is_empty() || st.needs && act.is_some());
        let mut row = div()
            .layer(format!("harness {}", h.title))
            .self_stretch()
            .flex_row()
            .gap(12)
            .pad(14, 0)
            .items_center()
            .border_bottom(palette::LINE)
            .bg(if open { palette::SELECTED_BG } else { "transparent" })
            .child(
                div().w(16).style("text-align", "center").font_size(13).color(text).text(st.mark),
            )
            .child(label)
            .children(chip.then(|| {
                div()
                    .layer("harness standing")
                    .pad(3, 8)
                    .font_size(13)
                    .color(text)
                    .border(line)
                    .bg(bg)
                    .panel_corners()
                    .text(st.word.clone())
            }))
            .children(act);
        if props.advanced {
            row = row.on_click(SheetAct::ShowHarness(h.name.clone())).child(
                div().font_mono().font_size(11).color(palette::DIM).text(if open {
                    "⌄"
                } else {
                    "›"
                }),
            );
        }
        body = body.child(row).children(failed(props, &h.name, state.as_ref()));
        if open {
            body = body.child(detail(&h.name, state.as_ref()));
        }
    }
    body
}

/// What its row offers to do: find its program, set Weft's plugin up in it,
/// or update the plugin. Setting up and updating rest while another update
/// runs.
fn act(props: &SheetProps, name: &str, state: &State) -> Option<Element> {
    let next = state.next()?;
    let (label, act) = match next {
        Next::Locate => ("desktop.updates.locate", SheetAct::Locate(name.to_string())),
        Next::SetUp => ("desktop.updates.set_up", SheetAct::SetupRun(name.to_string())),
        Next::Update => ("desktop.updates.update", SheetAct::SetupRun(name.to_string())),
        Next::SignIn => ("settings.apps.sign_in", SheetAct::SignIn(name.to_string())),
    };
    let tone = if next == Next::SignIn { Tone::Primary } else { Tone::Plain };
    let b = button(format!("btn {} {name}", word(label)), word(label), act, tone, Size::Bar);
    Some(match (next, props.setup) {
        (Next::Locate | Next::SignIn, _) | (_, None) => b,
        (_, Some(v)) => super::updates::resting_while_updating(props, v, b),
    })
}

/// Its row while its own login runs in the terminal under the page.
fn signing_in(title: &str) -> Element {
    div()
        .layer(format!("harness {title}"))
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(14, 0)
        .items_center()
        .border_bottom(palette::LINE)
        .child(
            div().w(16).style("text-align", "center").font_size(13).color(palette::TEAL).text("●"),
        )
        .child(div().flex_1().flex_col().gap(2).child(div().font_size(16).text(title)).child(
            div().font_size(13).color(palette::MUTED).text(word("settings.apps.signing_in")),
        ))
        .child(button(
            "btn Close sign-in",
            word("act.close"),
            SheetAct::EndSignIn,
            Tone::Plain,
            Size::Bar,
        ))
}

/// The app's own login, in a terminal under the page. Weft never reads it.
pub(super) fn login(props: &SheetProps) -> Option<Element> {
    let (project, pane) = props.signing_in?;
    let h = props.harnesses.find(&pane.harness)?;
    let words = h.sign_in.iter().flat_map(|s| &s.command);
    let command: Vec<&str> =
        std::iter::once(h.program.as_str()).chain(words.map(String::as_str)).collect();
    Some(crate::session_view::docked_terminal(
        210,
        (command.join(" "), word("settings.apps.login").to_string()),
        (project, pane.id),
    ))
}

/// Its row while something runs for it: its setup, step by step, as the
/// machine says it goes; a program the person found, being checked; or a
/// step the view says runs, and since when.
fn working(props: &SheetProps, name: &str, title: &str, state: Option<&State>) -> Option<Element> {
    use super::updates::{checking, setup_row, working_row};
    let layer = format!("harness {title}");
    if let Some(p) = props.machine_job("update", Some(name)).filter(|p| p.running()) {
        return Some(setup_row(layer, title, p));
    }
    if props.updating.as_ref().is_some_and(|(n, _)| n == name) {
        return Some(working_row(layer, title, String::new(), Some(checking()), (None, false)));
    }
    let Some(State::Running(_)) = state else { return None };
    let since = props.running_since.get(name).copied();
    Some(working_row(layer, title, state?.words(), None, (since, false)))
}

/// A step that failed, under its row: what it printed last, as it printed
/// it, or why its update failed, until it is run again or the app is ready.
fn failed(props: &SheetProps, name: &str, state: Option<&State>) -> Option<Element> {
    let under = |e: Element| {
        div()
            .self_stretch()
            .flex_row()
            .style("padding", "0 8px 12px 32px")
            .border_bottom(palette::LINE)
            .child(e)
    };
    match state {
        Some(State::Failed { said, .. }) if !said.is_empty() => Some(under(
            div()
                .layer("failed step output")
                .flex_1()
                .pad(10, 14)
                .bg(palette::TERMINAL_BG)
                .style("border-left", format!("2px solid {}", palette::RED))
                .font_mono()
                .font_size(12)
                .style("white-space", "pre")
                .text(said.clone()),
        )),
        Some(State::Ready { .. }) => None,
        _ => props.machine_job("update", Some(name)).and_then(super::updates::job_failed),
    }
}

/// An agent app opened: where its program is.
fn detail(host: &str, state: Option<&State>) -> Element {
    let found = !matches!(state, Some(State::NotFound));
    div().layer("harness detail").self_stretch().flex_col().style("padding-left", "22px").child(
        line_row(
            "harness program",
            word("desktop.harness.program"),
            Some(word(if found { "desktop.harness.found" } else { "desktop.harness.not_found" })),
        )
        .child(link(
            "harness find",
            SheetAct::Locate(host.to_string()),
            word("desktop.updates.locate"),
        )),
    )
}
