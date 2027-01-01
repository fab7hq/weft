//! What an agent asks, and its answers.

use weft_core::session::Ask;

use super::*;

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
    let ask = s.asks.iter().find(|ask| a.need == Need::Ask(ask.id));
    let (title, mut body) = asked((s, name), a.need, ask)?;
    if let Some(ask) = ask {
        body.extend(choices(project, s, a, ask, focus));
    }
    let go = proceed(project, s, ask.is_none() || a.answer(s).is_some());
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

fn line(t: String) -> Element {
    div().font_size(14).style("line-height", "21px").text(t)
}

/// What is asked, in a sentence, and what it is asked about.
fn asked(
    (s, name): (&Session, &str),
    need: Need,
    ask: Option<&Ask>,
) -> Option<(String, Vec<Element>)> {
    let h = &s.harness;
    Some(match need {
        Need::Trust => {
            let folder = code(&s.folder.display().to_string()).layer("request folder");
            (say("request.trust", h), vec![folder, line(say("request.in_terminal", h))])
        }
        Need::SignedOut => {
            (say("request.signed_out", h), vec![line(word("request.sign_in").into())])
        }
        Need::Hooks(n) | Need::Servers(n) => {
            let key = match (need, n) {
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
                body.extend(also_allows(also));
                (title, body)
            }
            What::Plan { plan, also } => {
                let title = fill("request.plan", &[("harness", h), ("project", name)]);
                let mut body = vec![crate::markdown_view::message(plan).layer("request plan")];
                body.extend(also_allows(also));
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
    })
}

/// What else a yes allows, when it allows more than what is shown over it.
fn also_allows(also: &serde_json::Map<String, serde_json::Value>) -> Option<Element> {
    let said = || code(&input_said(&serde_json::Value::Object(also.clone())));
    (!also.is_empty()).then(|| said().layer("request also"))
}

/// What the person picks from and writes in, for each part of `ask`.
fn choices(project: &Path, s: &Session, a: &Answering, ask: &Ask, focus: Focus) -> Vec<Element> {
    let mut body = Vec::new();
    let command = match &ask.what {
        What::Permission { command, .. } => command.as_deref(),
        What::Questions { .. } | What::Plan { .. } => None,
    };
    for (part, c) in chooses(ask, &s.harness).into_iter().enumerate() {
        body.extend(c.text.clone().map(|t| line(t).font_weight(500)));
        if !c.options.is_empty() {
            let picked = &a.picked[part];
            let rows = c.options.iter().enumerate().map(|(o, (label, about))| {
                let choose = SessionAct::Choose { part, option: o, many: c.many };
                let choose = session_act(project, s.pane, choose);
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
    body
}

/// Proceed, dim until what is asked has its answer.
fn proceed(project: &Path, s: &Session, ready: bool) -> Element {
    let mut go = button(
        "btn Proceed",
        word("request.proceed"),
        session_act(project, s.pane, SessionAct::Proceed),
        Tone::Primary,
        Size::Sheet,
    );
    if !ready {
        go.action = None;
        go = go.style("opacity", "0.45");
    }
    go
}

pub(super) fn code(text: &str) -> Element {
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
pub(super) fn input_said(input: &serde_json::Value) -> String {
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
pub(super) fn option(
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
        .child(
            rich(label, mono.into_iter().collect())
                .font_weight(if on { 600 } else { 500 })
                .style("max-width", "100%"),
        );
    if !about.is_empty() {
        let about = div().color(palette::MUTED).text(about.to_string());
        said = said.child(about.style("max-width", "100%"));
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
