//! The bar along the window's foot, shown while something waits on the person: a staged prompt, a Seal's
//! disposition, a device asking to connect, a device to remove, quitting.

use weft_core::asks_first::asks_first;
use weft_core::session::{Mark, Session};
use weft_core::words::{fill, word};

use crate::action::{Answer, BarAct};
use crate::app::{BottomBarState, SealQuestions};
use crate::daemon::{ProjectClient, Staged};
use crate::gpui::{Element, Run, div, palette, rich, span};
use crate::ui::{Size, Tone, asking_bar, bar_acts, button, note};

pub struct BottomBarProps<'a> {
    pub machine: &'a str,
    pub state: &'a BottomBarState,
    pub clients: &'a [ProjectClient],
    /// What a yes waits on the machine for, while it does.
    pub working: Option<&'a crate::waiting::Working>,
    /// What the machine would not do, until the person acts.
    pub failed: Option<&'a str>,
    /// The work a Seal is about, while its dialog is open.
    pub sealed: Option<&'a crate::seal_dialog::Sealed>,
    /// Eval's dialog, while it is open.
    pub eval: Option<Element>,
}

/// The bar: what waits on the person, or the tree's acts.
pub fn render_bottom_bar(props: &BottomBarProps) -> Element {
    // A device asking to be allowed is answered first, over anything.
    if let BottomBarState::AllowDevice { device_id, device_name, login } = props.state {
        return render_allow_device_bar(props.machine, device_id, device_name, login.as_deref());
    }
    if let Some((client, staged)) =
        props.clients.iter().find_map(|c| c.waiting.last().map(|s| (c, s)))
    {
        return render_staged_bar(client, staged);
    }
    match props.state {
        BottomBarState::QuitConfirm => render_quit_bar(props.clients),
        BottomBarState::AllowDevice { device_id, device_name, login } => {
            render_allow_device_bar(props.machine, device_id, device_name, login.as_deref())
        }
        BottomBarState::Sure { question, what, act, cost, stops, .. } => {
            render_sure((question, what), (act, *cost), stops.as_ref())
        }
        BottomBarState::EndAgent { project, pane } => {
            let agent = props.clients.iter().find(|c| c.root == *project);
            let zone = agent.map_or(0, |c| c.zone);
            let agent = agent.and_then(|c| c.agent(*pane));
            agent.map_or_else(div, |s| render_end_bar(project, *pane, s, zone))
        }
        BottomBarState::SealDisposition { project, eval, selected, reason, questions, note } => {
            let sealed = props.sealed.cloned().unwrap_or_default();
            let picked = (selected.as_str(), reason.as_deref());
            match questions {
                // Until its questions are read, the Seal waits: nothing to seal yet.
                SealQuestions::Reading => asking_bar("Seal disposition bar", palette::BLUE_BORDER)
                    .child(title(word("dialog.seal.title")))
                    .child(crate::waiting::busy_line(word("seal.q.reading"), palette::MUTED))
                    .child(bar_acts(vec![button(
                        "btn Cancel",
                        word("act.cancel"),
                        BarAct::Cancel,
                        Tone::Quiet,
                        Size::Bar,
                    )])),
                // The questions take the window's body; the bar is theirs.
                SealQuestions::Asking(_) => div().layer("Seal asks"),
                SealQuestions::Unasked => {
                    render_seal_disposition_bar(&sealed, project, eval, picked, note.as_ref())
                }
                // Not read: it goes as with none, and says why, with Try again.
                SealQuestions::Unread(why) => {
                    let again = crate::action::SheetAct::TryAgain {
                        project: project.clone(),
                        then: crate::daemon::Then::Questions { eval: eval.clone() },
                    };
                    let mut bar =
                        render_seal_disposition_bar(&sealed, project, eval, picked, note.as_ref());
                    let failed = crate::waiting::failed(
                        crate::waiting::could_not_read(why),
                        Some(again.into()),
                    );
                    bar.children.insert(1, failed);
                    bar
                }
            }
        }
        BottomBarState::Undo { commits, picked, .. } => render_undo_bar(commits, *picked),
        // Its dialog is drawn with what the window knows of its reader.
        BottomBarState::EvalAsk(_) => props.eval.clone().unwrap_or_else(div),
        // A yes still waiting on the machine keeps the bar as its working
        // bar until the answer comes; what failed is said beneath it.
        BottomBarState::None => match props.working {
            Some(w) => crate::waiting::working_bar(w, std::time::Instant::now())
                .children(props.failed.map(|f| failed_sentence(f).self_stretch())),
            None => div().children(props.failed.map(|f| failed_sentence(f).pad(10, 20))),
        },
    }
}

/// What the machine would not do, in amber where it was asked.
fn failed_sentence(said: &str) -> Element {
    div().layer("failed sentence").font_size(12).color(palette::AMBER).text(said.to_string())
}

fn title(text: impl Into<String>) -> Element {
    div().font_weight(600).font_size(15).text(text)
}

fn render_staged_bar(client: &ProjectClient, staged: &Staged) -> Element {
    let pane = client.view(staged.pane);
    let resolve = |answer| BarAct::Resolve {
        project: client.root.clone(),
        pending: staged.id.clone(),
        answer,
    };
    let cancel =
        button("btn Cancel", word("act.cancel"), resolve(Answer::No), Tone::Plain, Size::Sheet);

    // Its title, why, and the exact bytes Send types, when it types any, the
    // route's command marked.
    let typed = String::from_utf8_lossy(staged.typed()).into_owned();
    let command = typed.split_once(' ').map(|(c, _)| c).filter(|c| c.starts_with(['/', '$']));
    let into = (!typed.is_empty()).then(|| {
        let name = client.root.file_name().map(|n| n.to_string_lossy().into_owned());
        let target = match (name, pane) {
            (Some(n), Some(p)) => format!("{n} · {}", p.harness),
            (_, Some(p)) => p.harness.clone(),
            _ => String::new(),
        };
        div()
            .font_size(13)
            .color(palette::MUTED)
            .text(fill("dialog.ask.into", &[("target", &target)]))
    });
    // One run of text, so it reads from its first line and wraps in the box.
    let runs = command
        .as_ref()
        .map(|c| {
            (0..c.trim_end().len(), Run { color: Some(palette::BLUE_BORDER), ..Run::default() })
        })
        .into_iter()
        .collect();
    let payload = (!typed.is_empty()).then(|| {
        div()
            .layer("payload")
            .self_stretch()
            .pad(10, 12)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .font_mono()
            .font_size(12)
            .style("white-space", "pre-wrap")
            .style("max-height", "240px")
            .style("overflow-y", "auto")
            .color(palette::TEXT)
            .child(rich(typed.clone(), runs).self_stretch())
    });
    // A dialog whose yes stops something is amber, as its yes is.
    let accent = if staged.go.as_ref().is_some_and(|g| g.warn) {
        palette::AMBER
    } else {
        palette::BLUE_BORDER
    };
    // A dialog that types nothing names its work in its head, beside its
    // title, and says the rest in one line.
    let lines: Vec<String> =
        staged.why.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    let work = match lines.as_slice() {
        [first, _, ..] if typed.is_empty() && !first.ends_with(['.', '?', '!', ':']) => {
            Some(first.as_str())
        }
        _ => None,
    };
    let said: Vec<String> = match work {
        Some(_) => vec![lines[1..].join(" ")],
        None if typed.is_empty() => {
            (!lines.is_empty()).then(|| lines.join(" ")).into_iter().collect()
        }
        None => staged.why.lines().map(str::to_string).collect(),
    };
    let work = work.map(|w| div().font_size(13).color(palette::MUTED).text(w.to_string()));
    let go = staged.go.as_ref();
    asking_bar("Cancel / Send bar", accent)
        .child(
            div()
                .layer("dialog head")
                .flex_row()
                .gap(8)
                .items_center()
                .child(title(staged.what.clone()))
                .children(into)
                .children(work),
        )
        .children(said.into_iter().map(|l| note(l, palette::MUTED)))
        .children(payload)
        .child(
            div()
                .self_stretch()
                .flex_row()
                .gap(10)
                .items_center()
                .child(div().flex_1())
                .child(cancel)
                .child(yes_button(go, resolve(Answer::Yes))),
        )
}

/// A dialog's yes: Send, or the button it names, amber when it stops
/// something.
fn yes_button(go: Option<&weft_proto::Go>, yes: BarAct) -> Element {
    let (said, tone) = match go {
        Some(g) => (word(&g.word), if g.warn { Tone::Warn } else { Tone::Primary }),
        None => (word("act.send"), Tone::Primary),
    };
    button(format!("btn {said}"), said, yes, tone, Size::Sheet)
}

/// Undo's one dialog: the commits from where the work started up to now,
/// newest first, in a list that scrolls and keeps the one picked in view.
fn render_undo_bar(commits: &[weft_core::after_seal::Commit], picked: usize) -> Element {
    let row = |(at, c): (usize, &weft_core::after_seal::Commit)| {
        let on = at == picked;
        div()
            .layer(format!("commit {}", c.short))
            .on_click(BarAct::PickCommit(at))
            .flex_row()
            .items_center()
            .gap(12)
            .shrink_0()
            .h(34)
            .pad(0, 14)
            .bg(if on { palette::SELECTED_BG } else { palette::SURFACE })
            .border_bottom(palette::LINE)
            .child(
                div()
                    .w(12)
                    .h(12)
                    .shrink_0()
                    .style("border-radius", "6px")
                    .bg(if on { palette::BLUE_BORDER } else { palette::SURFACE })
                    .border(if on { palette::BLUE_BORDER } else { palette::DIM }),
            )
            .child(
                div()
                    .w(62)
                    .shrink_0()
                    .font_mono()
                    .font_size(12)
                    .color(palette::DIM)
                    .text(c.short.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .style("min-width", "0px")
                    .style("white-space", "nowrap")
                    .style("overflow", "hidden")
                    .style("text-overflow", "ellipsis")
                    .font_size(13)
                    .font_weight(if on { 600 } else { 400 })
                    .color(if on { palette::TEXT } else { palette::MUTED })
                    .text(c.subject.clone()),
            )
            .children(c.start.then(|| {
                div()
                    .font_mono()
                    .font_size(11)
                    .color(palette::BLUE_BORDER)
                    .text(word("dialog.undo.started"))
            }))
            .child(div().font_mono().font_size(11).color(palette::DIM).text(c.when.clone()))
    };
    let count = match commits.len() {
        1 => word("dialog.undo.count_one").to_string(),
        n => fill("dialog.undo.count", &[("n", &n.to_string())]),
    };
    let label = div()
        .flex_col()
        .gap(4)
        .w(96)
        .shrink_0()
        .child(
            div()
                .font_mono()
                .font_weight(600)
                .font_size(10)
                .color(palette::DIM)
                .text(word("dialog.undo.put_back")),
        )
        .child(div().font_size(12).color(palette::DIM).text(count));
    let tree = div()
        .layer("commits")
        .flex_col()
        .flex_1()
        .style("min-width", "0px")
        .style("max-height", "156px")
        .style("overflow-y", "auto")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .shows(picked)
        .children(commits.iter().enumerate().map(row));
    asking_bar("Undo bar", palette::AMBER_BORDER)
        .child(title(word("dialog.undo.title")))
        .child(
            div()
                .layer("undo list")
                .self_stretch()
                .flex_row()
                .gap(10)
                .items_start()
                .child(label)
                .child(tree),
        )
        .child(
            bar_acts(vec![
                button("btn Cancel", word("act.cancel"), BarAct::Cancel, Tone::Quiet, Size::Bar),
                button("btn Undo", word("offer.undo"), BarAct::Undo, Tone::Warn, Size::Bar),
            ])
            .layer("undo acts"),
        )
}

/// The Seal's one dialog when its Eval asked nothing: the work it is on, the
/// decision, and for anything but a yes an optional reason.
fn render_seal_disposition_bar(
    sealed: &crate::seal_dialog::Sealed,
    project: &std::path::Path,
    eval: &str,
    (selected, picked_reason): (&str, Option<&str>),
    note: Option<&(weft_core::export::NoteOn, bool)>,
) -> Element {
    let row = |label: &str| {
        div().flex_row().gap(10).items_center().font_size(13).child(
            div()
                .w(64)
                .font_mono()
                .font_weight(600)
                .font_size(10)
                .color(palette::DIM)
                .text(word(label)),
        )
    };
    let said = fill(
        if picked_reason.is_some() { "dialog.seal.records_why" } else { "dialog.seal.records" },
        &[
            ("disposition", &weft_core::tree::decision(selected)),
            ("work", if sealed.title.is_empty() { eval } else { &sealed.title }),
            ("agent", sealed.agent()),
        ],
    );
    asking_bar("Seal disposition bar", palette::BLUE_BORDER)
        .child(
            div()
                .flex_row()
                .gap(8)
                .items_center()
                .child(title(word("dialog.seal.title")))
                .child(div().font_size(13).color(palette::MUTED).text(sealed.line())),
        )
        .child(
            row("dialog.seal.decision")
                .child(crate::seal_dialog::decision_chips(project, eval, selected)),
        )
        .children(crate::seal_dialog::reason_chips(project, eval, selected, picked_reason).map(
            |chips| {
                row("dialog.seal.why")
                    .child(chips)
                    .child(span(word("dialog.seal.optional")).font_size(12).color(palette::DIM))
            },
        ))
        .children(note.map(|n| row("seal.q.git").child(crate::seal_dialog::note_tick(n))))
        .child(
            div()
                .layer("seal acts")
                .self_stretch()
                .flex_row()
                .gap(10)
                .items_center()
                .child(div().flex_1().font_size(13).color(palette::MUTED).text(said))
                .child(button(
                    "btn Cancel",
                    word("act.cancel"),
                    BarAct::Cancel,
                    Tone::Quiet,
                    Size::Bar,
                ))
                .child(button(
                    "btn Seal",
                    word("act.seal"),
                    BarAct::ConfirmSeal {
                        project: project.to_path_buf(),
                        eval: eval.to_string(),
                        disposition: selected.to_string(),
                        reason: picked_reason.map(str::to_string),
                    },
                    Tone::Primary,
                    Size::Bar,
                )),
        )
}

/// What goes on without the window: what works, or else every agent that is
/// open.
fn still_running(clients: &[ProjectClient]) -> Vec<String> {
    let stands = |works: bool| {
        let agents = clients.iter().flat_map(move |c| {
            let on = c.panes.iter().filter(move |p| {
                let mark = c.stands(p.id).map(|(mark, _)| mark);
                match works {
                    true => mark == Some(Mark::Works),
                    false => p.running,
                }
            });
            on.filter(|p| crate::team::pane_of(&c.weaves, p.id).is_none())
                .map(|p| p.harness.clone())
        });
        let mut names: Vec<String> = agents.collect();
        names.sort();
        names.dedup();
        names
    };
    let now = crate::tree_view::now_millis();
    let teams = clients.iter().flat_map(|c| c.weaves.iter().map(move |w| (c, w)));
    let mut names = stands(true);
    names
        .extend(teams.filter(|(_, w)| w.running).map(|(c, w)| crate::team::shown(c, w, now).title));
    if names.is_empty() { stands(false) } else { names }
}

/// "a, b and c"; past three, "a, b and 4 more".
fn and_list(names: &[String]) -> String {
    let (first, last) = match names {
        [] => return String::new(),
        [one] => return one.clone(),
        [first @ .., last] if first.len() < 3 => (first, last.clone()),
        [first, second, rest @ ..] => {
            let more = fill("list.more", &[("n", &rest.len().to_string())]);
            return and_list(&[format!("{first}, {second}"), more]);
        }
    };
    fill("list.and", &[("first", &first.join(", ")), ("last", &last)])
}

fn render_quit_bar(clients: &[ProjectClient]) -> Element {
    let names = still_running(clients);
    let (running, what) = match names.len() {
        1 => ("desktop.quit.running_one", "desktop.quit.what_one"),
        _ => ("desktop.quit.running", "desktop.quit.what"),
    };
    let running = fill(running, &[("names", &and_list(&names))]);
    asking_bar("Quit Weft bar", palette::BLUE_BORDER)
        .child(headed(word("desktop.quit.title"), running))
        .child(note(word(what), palette::MUTED))
        .child(bar_acts(vec![
            button("btn Close", word("act.close"), BarAct::Cancel, Tone::Plain, Size::Sheet),
            button(
                "btn Stop agents and quit",
                word("desktop.quit.stop"),
                BarAct::StopAgentsAndQuit,
                Tone::Danger,
                Size::Sheet,
            ),
            button(
                "btn Leave running and quit",
                word("desktop.quit.leave"),
                BarAct::LeaveRunningAndQuit,
                Tone::Primary,
                Size::Sheet,
            ),
        ]))
}

/// A bar's title, and what it is about beside it.
fn headed(said: &str, about: String) -> Element {
    div()
        .layer("dialog head")
        .flex_row()
        .gap(8)
        .items_center()
        .child(title(said))
        .child(div().font_size(13).color(palette::MUTED).text(about))
}

/// Ending an agent: what stays, and what stops with it.
fn render_end_bar(project: &std::path::Path, pane: u32, s: &Session, zone: i64) -> Element {
    let works = (s.turn == Some(true)).then(|| note(word("desktop.end.works"), palette::AMBER));
    let still = crate::session_view::still(s, zone).map(|(said, one)| {
        let key = if one { "desktop.end.still_one" } else { "desktop.end.still_all" };
        note(fill(key, &[("still", &said)]), palette::AMBER)
    });
    let end = BarAct::EndAgent { project: project.to_path_buf(), pane };
    let (asks, about) = (asks_first("end_agent"), [("harness", s.harness.as_str())]);
    asking_bar("End agent bar", palette::AMBER)
        .child(title(asks.question(&about)))
        .child(note(asks.what(&about), palette::MUTED))
        .children(works)
        .children(still)
        .child(bar_acts(vec![
            button("btn Close", word("act.close"), BarAct::Cancel, Tone::Plain, Size::Sheet),
            button("btn End", asks.yes(), end, Tone::Warn, Size::Sheet),
        ]))
}

fn render_allow_device_bar(
    machine: &str,
    device_id: &str,
    device_name: &str,
    login: Option<&str>,
) -> Element {
    let answer = |yes| BarAct::AllowDevice { device: device_id.to_string(), yes };
    let mut bar = asking_bar("Allow a device bar", palette::BLUE_BORDER)
        .child(title(fill("desktop.allow.ask", &[("device", device_name), ("machine", machine)])));
    if let Some(login) = login {
        bar = bar.child(note(fill("web.add.signed_in", &[("login", login)]), palette::MUTED));
    }
    bar.child(note(word("desktop.allow.holding"), palette::MUTED)).child(bar_acts(vec![
        button("btn Refuse", word("desktop.allow.refuse"), answer(false), Tone::Plain, Size::Sheet),
        button("btn Allow", word("desktop.allow.allow"), answer(true), Tone::Primary, Size::Sheet),
    ]))
}

/// The confirmation before an act, over the window: its question, what it
/// does, what stops with it, Cancel, and the act, in red when it cannot be
/// undone or stops something.
fn render_sure(
    (question, what): (&str, &str),
    (act, cost): (&str, weft_core::asks_first::Cost),
    stops: Option<&crate::closing::Stops>,
) -> Element {
    let tone = match cost {
        weft_core::asks_first::Cost::Go => Tone::Primary,
        _ => Tone::Danger,
    };
    let said = |text: &str| {
        div().self_stretch().font_size(14).color(palette::MUTED).text(text.to_string())
    };
    let panel = div()
        .layer("Sure dialog")
        .w(420)
        .flex_col()
        .gap(12)
        .pad(24, 24)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .child(div().font_weight(600).font_size(17).text(question))
        .child(said(what))
        .children(stops.map(render_stops))
        .children(stops.map(|s| said(s.after)))
        .child(bar_acts(vec![
            button("btn Cancel", word("act.cancel"), BarAct::Cancel, Tone::Plain, Size::Sheet),
            button(format!("btn {act}"), act, BarAct::Proceed, tone, Size::Sheet),
        ]));
    div()
        .layer("Sure")
        .style("position", "absolute")
        .style("inset", "0")
        .bg(palette::SCRIM)
        .flex_col()
        .items_center()
        .justify_center()
        .child(panel)
}

/// What stops: a line each, its shape, its name and how it stands. A long
/// list scrolls, so the buttons stay in the window.
fn render_stops(stops: &crate::closing::Stops) -> Element {
    let row = |r: &crate::closing::Stop| {
        div()
            .self_stretch()
            .shrink_0()
            .flex_row()
            .items_center()
            .gap(10)
            .pad(8, 0)
            .border_bottom(palette::LINE)
            .child(div().shrink_0().font_mono().font_size(10).color(r.colour).text(r.shape))
            .child(crate::tree_view::line(r.name.clone()).flex_1().font_size(13).font_weight(500))
            .child(
                div()
                    .shrink_0()
                    .font_mono()
                    .font_size(12)
                    .color(palette::MUTED)
                    .text(r.said.clone()),
            )
    };
    div()
        .layer("what stops")
        .self_stretch()
        .flex_col()
        .style("max-height", "260px")
        .style("overflow-y", "auto")
        .border_top(palette::LINE)
        .children(stops.rows.iter().map(row))
}
