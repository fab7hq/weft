//! Settings › Agent apps: inspect, set up and tune, never add. Each harness
//! this Weft supports and how it stands, in plain words, with its act when it
//! needs one: find its program, set Weft's plugin up in it, or update the
//! plugin, each step shown as it runs.

use weft_core::harness::Harness;
use weft_core::limits::Limit;
use weft_core::onboarding::{Account, Next, State};
use weft_core::uses;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Focus, SheetAct};
use crate::daemon::Whose;
use crate::gpui::{Element, div, input_el, palette};
use crate::icons::Icon;
use crate::session_view::{group_name, used};
use crate::ui::{Size, Tone, button, icon_only};
use crate::waiting::Progress;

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

/// What stands for an account's id while a new one is named.
pub const NEW_ACCOUNT: &str = "add";

/// The key an account's name is typed under.
pub(super) fn account_key(app: &str, account: &str) -> Vec<String> {
    ["accounts", app, account].map(String::from).to_vec()
}

/// The name of an account while it is typed: its field, and what goes on with
/// it or leaves it.
pub(super) fn naming(props: &SheetProps, app: &str, account: &str) -> Option<Element> {
    props.setting_editing.filter(|k| **k == account_key(app, account))?;
    let field = div()
        .layer("account name")
        .aria_label(word("accounts.name"))
        .w(260)
        .style("min-width", "0")
        .pad(6, 10)
        .bg(palette::SURFACE_ALT)
        .border(palette::BLUE_BORDER)
        .child(input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(15));
    let go = if account == NEW_ACCOUNT { "settings.apps.sign_in" } else { "team.save" };
    let go =
        button("btn Name account", word(go), SheetAct::CommitSetting, Tone::Primary, Size::Bar);
    let leave = icon_only("drop account name", Icon::Close, word("act.cancel"));
    Some(
        div()
            .self_stretch()
            .flex_row()
            .gap(8)
            .items_center()
            .child(field)
            .child(go)
            .child(leave.on_click(SheetAct::DropSetting)),
    )
}

fn state_of(props: &SheetProps, name: &str) -> Option<State> {
    props.setup?.rows.iter().find(|r| r.name == name).map(|r| r.state.clone())
}

/// The version of it that is here, and the one Weft was last checked on.
fn version(props: &SheetProps, h: &Harness) -> Option<String> {
    let row = props.setup?.rows.iter().find(|r| r.name == h.name)?;
    let here = row.version.as_deref()?;
    Some(match &h.verified {
        Some(on) => fill("settings.apps.version", &[("version", here), ("verified", on)]),
        None => here.to_string(),
    })
}

/// How many agent apps need the person, as the list of sections says.
pub(super) fn needing(props: &SheetProps) -> usize {
    let needs = |h: &&Harness| {
        let state = state_of(props, &h.name);
        standing(state.as_ref()).needs || !accounts(props, &h.name).iter().all(rests)
    };
    props.harnesses.iter().filter(needs).count()
}

/// The accounts Weft has of an app that can have several, once it is here.
fn accounts<'a>(props: &SheetProps<'a>, app: &str) -> &'a [Account] {
    let row = props.setup.and_then(|v| v.row(app));
    row.and_then(|r| r.accounts.as_deref()).unwrap_or_default()
}

fn rests(a: &Account) -> bool {
    !standing(Some(&a.state)).needs
}

pub(super) fn render(props: &SheetProps) -> Element {
    let machine = [("machine", props.machine)];
    let mut body = div().layer("harnesses").self_stretch().flex_col();
    for h in props.harnesses.iter() {
        let state = state_of(props, &h.name);
        let row = props.setup.and_then(|v| v.row(&h.name));
        if row.is_some_and(|r| r.accounts.is_some() && r.state != State::NotFound) {
            body = body.children(with_accounts(props, h));
            continue;
        }
        if props.signing_in.is_some_and(|(_, p)| p.harness == h.name) {
            body = body.child(signing_in(&h.title));
            continue;
        }
        let job = props.machine_job("update", Some(&h.name));
        // Its setup running, or its program being checked: shown as it goes.
        if let Some(working) = working(props, &h.name, &h.title, state.as_ref()) {
            body = body.child(working).children(failed(job, state.as_ref()));
            continue;
        }
        let st = standing(state.as_ref());
        let title = div().font_size(16).text(h.title.clone());
        let mut label = div().flex_1().flex_col().gap(2).style("min-width", "0px").child(title);
        if let Some(version) = version(props, h) {
            label =
                label.child(div().font_mono().font_size(12).color(palette::MUTED).text(version));
        }
        if let Some(what) = st.what {
            label =
                label.child(div().font_size(13).color(palette::MUTED).text(fill(what, &machine)));
        }
        // What it needs is in its line, and its button says what is done.
        let act = state.as_ref().and_then(|s| act(props, &h.name, "", s));
        let said = !(st.word.is_empty() || st.needs && act.is_some());
        let left = row.and_then(|r| left(props, &r.limits));
        let line = div()
            .layer(format!("harness {}", h.title))
            .self_stretch()
            .flex_row()
            .gap(12)
            .pad(14, 0)
            .items_center()
            .child(
                div()
                    .w(16)
                    .style("text-align", "center")
                    .font_size(13)
                    .color(st.tone.0)
                    .text(st.mark),
            )
            .child(label)
            .children(said.then(|| chip(&st)))
            .children(act);
        body = body.child(with_left(line, left)).children(failed(job, state.as_ref()));
    }
    body
}

/// An app the person can have several accounts of: how it stands, then each
/// account with what it needs, its name to change, and taking it out of Weft.
fn with_accounts(props: &SheetProps, h: &Harness) -> Vec<Element> {
    let app = h.name.as_str();
    let state = state_of(props, app);
    let all = accounts(props, app);
    let st = standing(state.as_ref());
    let (mark, (colour, ..)) = match all.iter().all(rests) {
        true => (st.mark, st.tone),
        false => ("■", WARN),
    };
    let new = props.signs_in.filter(|_| props.signing_in.is_some_and(|(_, p)| p.harness == app));
    let new = new.and_then(|w| match w {
        Whose::New(name) => Some(signing_in_to(name)),
        Whose::Account(_) => None,
    });
    let new = new.or_else(|| {
        Some(with_left(account_row("new").child(naming(props, app, NEW_ACCOUNT)?), None))
    });
    let add = match &state {
        _ if new.is_some() => None,
        Some(s @ State::NoAccount) => act(props, app, "", s),
        _ => {
            let add = SheetAct::EditSetting(account_key(app, NEW_ACCOUNT));
            Some(super::settings::link("add account", add, word("accounts.add")).font_size(13))
        }
    };
    let none = (state == Some(State::NoAccount)).then(|| word("settings.apps.no_account"));
    let said = |text: String| div().font_size(13).color(palette::MUTED).text(text);
    let version = version(props, h).map(|v| said(v).font_mono().font_size(12));
    let head = div()
        .layer(format!("harness {}", h.title))
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(14, 0)
        .items_center()
        .border_bottom(palette::LINE)
        .child(div().w(16).style("text-align", "center").font_size(13).color(colour).text(mark))
        .child(
            div()
                .flex_1()
                .flex_col()
                .gap(2)
                .style("min-width", "0px")
                .child(div().font_size(16).text(h.title.clone()))
                .children(version)
                .children(none.map(|n| said(n.to_string()))),
        )
        .children(add);
    let mut out = vec![head];
    for a in all {
        out.push(account(props, app, a));
        out.extend(failed(props.account_job(app, &a.id), Some(&a.state)));
    }
    out.extend(new);
    out
}

fn account_row(layer: &str) -> Element {
    div()
        .layer(format!("account {layer}"))
        .self_stretch()
        .flex_row()
        .gap(12)
        .items_center()
        .style("min-height", "34px")
        .style("padding", "6px 0 6px 28px")
}

/// A row, with what is left of its plan under it once that is told.
fn with_left(row: Element, left: Option<Element>) -> Element {
    let Some(left) = left else { return row.border_bottom(palette::LINE) };
    let both = div().self_stretch().flex_col().border_bottom(palette::LINE);
    both.child(row.style("padding-bottom", "6px")).child(left)
}

/// What is left of a plan, two beside each other: each limit, or the limits
/// of each group of models under its name.
fn left(props: &SheetProps, limits: &[Limit]) -> Option<Element> {
    const WIDE: u32 = 274;
    let zone = props.own_link.or(props.clients.first()).map_or(0, |c| c.zone);
    let line = |u: &uses::Use| used(u, WIDE).w(WIDE).style("padding", "5px 0");
    let mut groups = uses::limits(limits, crate::tree_view::now_millis(), zone);
    // The plan's own, with no name, stand one to a place.
    let named = groups.iter().any(|g| g.name.is_some());
    if !named {
        groups = groups
            .into_iter()
            .flat_map(|g| g.limits)
            .map(|u| uses::Group { name: None, limits: vec![u] })
            .collect();
    }
    let mut cells = groups
        .iter()
        .map(|g| {
            let name = match &g.name {
                Some(name) => Some(group_name(name)),
                // Level with the ones beside it.
                None => named.then(|| div().h(17)),
            };
            let name = name.map(|n| n.style("padding-bottom", "5px"));
            let cell = div().w(WIDE).shrink_0().flex_col();
            cell.children(name).children(g.limits.iter().map(line))
        })
        .peekable();
    cells.peek()?;
    let pairs = std::iter::from_fn(|| {
        let two: Vec<Element> = cells.by_ref().take(2).collect();
        (!two.is_empty()).then(|| div().flex_row().gap(24).children(two))
    });
    let all = div().layer("limits").self_stretch().flex_col();
    Some(all.style("padding", "0 0 14px 28px").children(pairs))
}

/// An account's name, and under it who it is or what goes on with it.
fn account_said(name: &str, said: Option<String>) -> Element {
    let said = said.map(|said| {
        let line = div().font_size(13).color(palette::MUTED).style("overflow", "hidden");
        line.style("text-overflow", "ellipsis").style("white-space", "nowrap").text(said)
    });
    let name = div().font_size(15).text(name.to_string());
    div().flex_1().flex_col().style("min-width", "0px").child(name).children(said)
}

/// An account whose login runs in the terminal under the page.
fn signing_in_to(name: &str) -> Element {
    let said = account_said(name, Some(word("settings.apps.signing_in").to_string()));
    with_left(account_row(name).child(said).child(close_login()), None)
}

fn account(props: &SheetProps, app: &str, a: &Account) -> Element {
    if props.signs_in_to(app, &a.id) {
        return signing_in_to(&a.name);
    }
    if let Some(field) = naming(props, app, &a.id) {
        return with_left(account_row(&a.name).child(field), None);
    }
    let row = account_row(&a.name);
    let runs = props.account_job(app, &a.id).filter(|p| p.running());
    let step = runs.map(|p| {
        let step = p.now_step().map(crate::waiting::step_said);
        p.place().into_iter().chain(step).collect::<Vec<_>>().join(" · ")
    });
    let step = step.or_else(|| matches!(a.state, State::Running(_)).then(|| a.state.words()));
    if let Some(step) = step {
        let row = row.child(account_said(&a.name, Some(step))).child(crate::waiting::dot());
        return with_left(row, left(props, &a.limits));
    }
    let st = standing(Some(&a.state));
    let machine = [("machine", props.machine)];
    let what = st.what.map(|w| fill(w, &machine).trim_end_matches('.').to_string());
    let said: Vec<String> = a.email.iter().cloned().chain(what).collect();
    let act = act(props, app, &a.id, &a.state);
    let chip = act.is_none().then(|| chip(&st));
    let bare = |layer: &str, icon, key: &str| {
        icon_only(format!("{layer} {}", a.name), icon, &fill(key, &[("account", &a.name)]))
    };
    let rename = SheetAct::EditSetting(account_key(app, &a.id));
    let remove = SheetAct::RemoveAccount { app: app.into(), account: a.id.clone() };
    let row = row
        .child(account_said(&a.name, (!said.is_empty()).then(|| said.join(" · "))))
        .children(chip)
        .children(act)
        .child(bare("rename", Icon::Edit, "accounts.rename").on_click(rename))
        .child(bare("remove", Icon::Close, "accounts.remove").on_click(remove));
    with_left(row, left(props, &a.limits))
}

/// How it stands, in a word.
fn chip(st: &Standing) -> Element {
    let (text, line, bg) = st.tone;
    div()
        .layer("harness standing")
        .pad(3, 8)
        .font_size(13)
        .color(text)
        .border(line)
        .bg(bg)
        .panel_corners()
        .text(st.word.clone())
}

/// What its row offers to do: find its program, set Weft's plugin up in it,
/// or update the plugin. Setting up and updating rest while another update
/// runs.
fn act(props: &SheetProps, name: &str, account: &str, state: &State) -> Option<Element> {
    let next = state.next()?;
    let (app, account) = (name.to_string(), account.to_string());
    let (label, act) = match next {
        Next::Locate => ("desktop.updates.locate", SheetAct::Locate(app)),
        Next::SetUp => ("desktop.updates.set_up", SheetAct::SetupRun { target: app, account }),
        Next::Update => ("desktop.updates.update", SheetAct::SetupRun { target: app, account }),
        Next::SignIn => ("settings.apps.sign_in", SheetAct::SignIn { app, account }),
        Next::AddAccount => {
            ("accounts.add_first", SheetAct::EditSetting(account_key(name, NEW_ACCOUNT)))
        }
    };
    let waits = matches!(next, Next::SetUp | Next::Update);
    let go = matches!(next, Next::SignIn | Next::AddAccount);
    let tone = if go { Tone::Primary } else { Tone::Plain };
    let b = button(format!("btn {} {name}", word(label)), word(label), act, tone, Size::Bar);
    Some(match (waits, props.setup) {
        (false, _) | (_, None) => b,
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
        .child(close_login())
}

fn close_login() -> Element {
    button("btn Close sign-in", word("act.close"), SheetAct::EndSignIn, Tone::Plain, Size::Bar)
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
fn failed(job: Option<&Progress>, state: Option<&State>) -> Option<Element> {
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
        _ => job.and_then(super::updates::job_failed),
    }
}
