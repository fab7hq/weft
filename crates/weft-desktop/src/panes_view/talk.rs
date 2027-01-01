//! A conversation drawn: the person's words, the agent's, and each step.

use super::*;

/// The id a pane's conversation scroll is kept under.
pub(crate) fn conversation_id(project: &std::path::Path, pane: u32) -> String {
    format!("{} {}", project.display(), pane)
}

/// Over a pane scrolled away from its newest line, bottom right: the way back to it.
pub(super) fn to_end(project: &std::path::Path, pane: u32) -> Element {
    div()
        .layer("scroll to end")
        .aria_label(words::word("panes.to_end"))
        .on_click(PaneAct::ToEnd { project: project.to_path_buf(), pane })
        .style("position", "absolute")
        .style("right", "20px")
        .style("bottom", "20px")
        .style("width", "32px")
        .style("height", "32px")
        .flex_row()
        .items_center()
        .justify_center()
        .bg(palette::SURFACE)
        .border(palette::LINE_HOVER)
        .font_size(16)
        .color(palette::TEXT)
        .text("↓")
}

/// When something of a conversation was: its time, and its day when that is
/// not today.
pub(super) fn when(at: i64, zone: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    weft_core::sessions::when(at, crate::tree_view::now_millis(), zone)
}

/// Over a turn that nobody prompted: what began it.
pub(super) fn woke(by: &Woken, zone: i64) -> Element {
    let (mark, name, code, said) = by.line();
    let ink = match (by.kind, by.how) {
        (weft_core::session::Kind::Wake, _) => palette::ORANGE,
        (_, Some(How::Finished)) => palette::TEAL,
        (_, Some(How::Failed)) => palette::RED,
        _ => palette::MUTED,
    };
    let (first, then) = match by.kind {
        weft_core::session::Kind::Wake if name.is_empty() => (said.to_string(), None),
        weft_core::session::Kind::Wake => (format!("{said} · {name}"), None),
        _ => (name, Some(said)),
    };
    let what = div()
        .style("min-width", "0")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .style("white-space", "nowrap");
    let what = if code { what.font_mono().font_size(12) } else { what };
    let line = div()
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(8)
        .style("padding-top", "12px")
        .border_top(palette::LINE)
        .font_size(13)
        .style("line-height", "18px")
        .color(palette::MUTED)
        .child(div().shrink_0().font_size(11).color(ink).text(mark))
        .child(what.text(first))
        .children(then.map(|said| div().shrink_0().text(said)))
        .child(div().flex_1())
        .child(
            div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(when(by.at, zone)),
        );
    div().layer("woken").self_stretch().flex_col().style("padding", "18px 0 6px 0").child(line)
}

/// What stands in an agent's conversation besides what was said: what began
/// a turn by itself, each request answered, and each Eval of it, which opens.
pub(super) fn kept_of(
    props: &PanesProps,
    client: &ProjectClient,
    s: &Session,
) -> Vec<(i64, Element)> {
    let talk = props.talks.get(&(client.root.clone(), s.pane));
    let answered = talk.into_iter().flat_map(|t| &t.answered).map(|(at, said)| {
        let note = div()
            .layer("answered")
            .self_stretch()
            .flex_row()
            .justify_center()
            .font_mono()
            .font_size(11)
            .color(palette::DIM)
            .text(said.clone());
        (*at, note)
    });
    let evals = s.unit.as_deref().map(|unit| eval_page::done(&client.work.record, unit));
    let evals = evals.unwrap_or_default().into_iter().enumerate().map(|(n, e)| {
        let clock = when(e.at, client.zone);
        let said = format!("{} {} · {clock} · {} ›", words::word("evline.eval"), n + 1, e.found);
        let open = crate::action::SheetAct::EvalView { project: client.root.clone(), eval: e.id };
        let link = div()
            .layer(format!("eval {}", n + 1))
            .on_click(open)
            .self_stretch()
            .font_size(13)
            .color(palette::BLUE_BORDER)
            .text(said);
        (e.at, link)
    });
    let woken = s.woken.iter().map(|by| (by.at, woke(by, client.zone)));
    let mut all: Vec<_> = woken.chain(answered).chain(evals).collect();
    all.sort_by_key(|(at, _)| *at);
    all
}

/// The files that went with a message, drawn, beside what the window has of
/// files.
pub(super) fn with_files<'a>(
    sent: &[weft_core::files::SentFile],
    at: (&std::path::Path, u32),
    files: &'a crate::files::Files,
) -> (&'a crate::files::Files, Option<Element>) {
    (files, (!sent.is_empty()).then(|| crate::files::sent(sent, at, files)))
}

/// A message of the person's.
/// `by`: who asked, when it is not the person.
pub(super) fn person(
    text: &str,
    beside: &str,
    sent: Option<(&Stepped, FileAct, bool)>,
    by: Option<&str>,
    (files, attached): (&crate::files::Files, Option<Element>),
    not_there: Option<(&'static str, Element)>,
) -> Element {
    let step = sent.as_ref().map(|(sent, ..)| sent.step);
    let colour = step.map_or(palette::BLUE_BORDER, crate::session_view::step_colour);
    let named = div()
        .flex_row()
        .gap(8)
        .child(span(by.unwrap_or("YOU")).font_weight(600).color(palette::BLUE_BORDER))
        .children(step.map(|s| span(s.name()).font_weight(600).color(colour)));
    div()
        .layer("msg you")
        .self_stretch()
        .style("position", "relative")
        .flex_col()
        .gap(4)
        .style("padding", "12px 16px 12px 19px")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(edge_bar("left", 3, not_there.as_ref().map_or(colour, |(edge, _)| *edge)))
        .child(
            div()
                .self_stretch()
                .flex_row()
                .justify_between()
                .font_mono()
                .font_size(11)
                .child(named)
                .child(
                    div()
                        .flex_row()
                        .gap(8)
                        .items_center()
                        .children((!text.is_empty()).then(|| copy_sign(text, files)))
                        .child(span(beside).color(palette::DIM)),
                ),
        )
        .children(
            (!text.is_empty() || attached.is_none())
                .then(|| div().font_size(14).style("line-height", "21px").text(text)),
        )
        .children(attached)
        .children(sent.map(|(sent, unfold, open)| all_sent(text, sent, unfold, open)))
        .children(not_there.map(|(_, line)| line))
}

/// The whole message as its app wrote it, to the clipboard: on the message
/// under the pointer, no taller than the line it stands on.
pub(super) fn copy_sign(text: &str, files: &crate::files::Files) -> Element {
    let (sign, said, ink) = match files.copied.as_deref() == Some(text) {
        true => (crate::icons::Icon::Check, "copied", palette::TEAL),
        false => (crate::icons::Icon::Copy, "copy", palette::MUTED),
    };
    div().layer("copy place").style("position", "relative").w(26).h(14).shrink_0().on_point().child(
        div()
            .layer("btn Copy")
            .role("button")
            .aria_label(words::word(said))
            .on_click(crate::action::WindowAct::Copy(text.to_string()))
            .style("position", "absolute")
            .style("top", "-4px")
            .style("left", "0")
            .w(26)
            .h(22)
            .flex_row()
            .items_center()
            .justify_center()
            .child(crate::icons::icon(sign, ink).w(14).h(14)),
    )
}

/// What went with a step's message: how many rules, and opened, all of it.
pub(super) fn all_sent(words: &str, sent: &Stepped, unfold: FileAct, open: bool) -> Element {
    let said = match sent.rules.len() {
        0 => words::word("steps.no_rules").to_string(),
        1 => words::word("steps.one_rule").to_string(),
        n => words::fill("steps.rules", &[("n", &n.to_string())]),
    };
    let whole = open.then(|| {
        div()
            .layer("step sent whole")
            .self_stretch()
            .pad(10, 12)
            .bg(palette::CANVAS)
            .border(palette::LINE)
            .font_mono()
            .font_size(12)
            .style("line-height", "19px")
            .text(sent.whole(words))
    });
    let caret = if open { "▾" } else { "▸" };
    div()
        .self_stretch()
        .flex_col()
        .gap(6)
        .style("padding-top", "4px")
        .child(
            div()
                .layer("step sent")
                .on_release(unfold)
                .font_size(12)
                .style("line-height", "18px")
                .color(palette::MUTED)
                .text(format!("{caret} {said}")),
        )
        .children(whole)
}

/// What unfolds a message's step, and whether it is unfolded.
pub(super) fn sent_of<'a>(
    sent: Option<&'a Stepped>,
    (project, pane): (&std::path::Path, u32),
    id: &str,
    files: &crate::files::Files,
) -> Option<(&'a Stepped, FileAct, bool)> {
    let key = (project.to_path_buf(), pane, id.to_string());
    let open = files.unfolded.contains(&key);
    Some((sent?, FileAct::Unfold { project: key.0, pane, item: key.2 }, open))
}

pub(super) fn render_conversation_viewport(
    props: &PanesProps,
    g_idx: usize,
    tab: &SavedPaneTab,
    (client, s): (&ProjectClient, &Session),
    speaks: Option<&str>,
) -> Element {
    let zone = client.zone;
    let harness = &s.harness;
    let has_items = props.conversations.contains_key(&(tab.project.clone(), tab.pane));
    let supports_conversation =
        has_items || client.harnesses.find(harness).is_none_or(|h| h.conversation.is_some());

    // The blocks are the scroll's own children, so one that was at the top
    // stays there when an older page goes in above it.
    let mut chat_col = Vec::new();

    if !supports_conversation {
        chat_col.push(
            div()
                .layer("conversation unreadable")
                .self_stretch()
                .font_size(14)
                .color(palette::MUTED)
                .text(words::say("web.conversation.unreadable", harness)),
        );
    } else if let Some(items) = props.conversations.get(&(tab.project.clone(), tab.pane)) {
        // The page before, while it is read or when it could not be.
        let older = crate::daemon::Then::Older { pane: tab.pane };
        chat_col.extend(reading(client, older));
        chat_col.extend(conversation_blocks(
            items,
            &Whose::own(speaks.unwrap_or(harness), &tab.project, tab.pane),
            props.files,
            props.unfolded_steps,
            (s.turn == Some(true) && client.lost.is_none(), zone),
            kept_of(props, client, s),
        ));
    }
    let landed = client.view(tab.pane).map_or(&[][..], |v| &v.landed);
    let items = props.conversations.get(&(tab.project.clone(), tab.pane));
    let coming = crate::app::session::coming(landed, &s.sending, items.map_or(&[], |i| i));
    chat_col.extend(coming.into_iter().map(|(m, sending)| {
        let sent = sent_of(m.sent.as_ref(), (&tab.project, tab.pane), &m.id, props.files);
        let went = crate::files::going(m);
        let clock = match sending {
            true => words::word("session.sending").to_string(),
            false => when(m.at, zone),
        };
        let with = with_files(&went, (&tab.project, tab.pane), props.files);
        person(m.theirs(), &clock, sent, None, with, None)
    }));
    let at = (tab.project.as_path(), client.is_connected());
    chat_col.extend(s.inbox.iter().map(|m| {
        let sent = sent_of(m.sent.as_ref(), (&tab.project, tab.pane), &m.id, props.files);
        let went = crate::files::going(m);
        let with = with_files(&went, (&tab.project, tab.pane), props.files);
        let state = crate::session_view::not_with_agent(at, s, m);
        person(m.theirs(), &when(m.at, zone), sent, None, with, Some(state))
    }));
    chat_col.extend(crate::session_view::render_now(s, crate::tree_view::now_millis()));
    chat_col.extend(render_stopped(s, zone));
    let answering =
        props.talks.get(&(tab.project.clone(), tab.pane)).and_then(|t| t.answering.as_ref());
    chat_col.extend(answering.and_then(|a| {
        let focus = if props.panes.focused_group == g_idx { props.focus } else { Focus::Terminal };
        let since = client.row_of(s.pane).map(|r| r.last);
        let when = since.filter(|at| *at > 0).map(|at| when(at, zone));
        render_request((&tab.project, &client.name), when, s, a, focus)
    }));

    // Nothing read yet: lines that breathe while it comes, or why it could not be.
    if supports_conversation && !has_items {
        let then = crate::daemon::Then::Conversation { pane: tab.pane };
        chat_col.extend(reading(client, then));
    }

    scrolls(&tab.project, tab.pane, chat_col)
}

/// The conversation of the agent in front, as `speaks` says it there, for a
/// page of its own.
pub fn talk_in_front(props: &PanesProps, speaks: &str) -> Option<Element> {
    let g = props.panes.focused_group.min(props.panes.groups.len().checked_sub(1)?);
    let group = &props.panes.groups[g];
    let tab = group.tabs.get(group.active_tab)?;
    Some(render_conversation_viewport(props, g, tab, agent_of(props, tab)?, Some(speaks)))
}

/// What was said in a session no pane holds, read as `pane`.
pub fn past_talk(
    client: &ProjectClient,
    pane: u32,
    items: Option<&Vec<Item>>,
    harness: &str,
    files: &crate::files::Files,
    unfolded_steps: &HashSet<(PathBuf, u32, usize)>,
) -> Element {
    use crate::daemon::Then;
    let root = client.root.as_path();
    let blocks = match items {
        None => reading(client, Then::Conversation { pane }).into_iter().collect(),
        Some(items) => {
            let at = (false, client.zone);
            let whose = Whose::own(harness, root, pane);
            let blocks = conversation_blocks(items, &whose, files, unfolded_steps, at, Vec::new());
            reading(client, Then::Older { pane }).into_iter().chain(blocks).collect()
        }
    };
    scrolls(root, pane, blocks)
}

/// A conversation's blocks in a column that scrolls, with the way to its end.
pub(super) fn scrolls(project: &std::path::Path, pane: u32, blocks: Vec<Element>) -> Element {
    let id = conversation_id(project, pane);
    let scroll = div()
        .layer("pane conversation")
        .id(id.clone())
        .self_stretch()
        .flex_1()
        .flex_col()
        .pad(24, 20)
        .items_center()
        .bg(palette::TERMINAL_BG)
        .gap(16)
        .style("min-height", "0")
        .style("overflow-y", "auto")
        .style("overflow-x", "hidden")
        .at_top(PaneAct::Older { project: project.to_path_buf(), pane })
        .children(blocks.into_iter().map(|block| block.self_stretch().style("min-width", "0")));
    div()
        .layer("pane conversation box")
        .takes_files(project, pane)
        .self_stretch()
        .flex_1()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(scroll)
        .child(to_end(project, pane).ends("pane conversation", &id))
}

/// A conversation's read while it comes, or why it could not be read.
pub(super) fn reading(c: &ProjectClient, then: crate::daemon::Then) -> Option<Element> {
    if c.owes(&then) {
        return Some(crate::waiting::loading(&[520, 640, 380]).style("width", "100%"));
    }
    let why = c.refused.get(&then)?;
    let again = crate::action::SheetAct::TryAgain { project: c.root.clone(), then };
    Some(crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into())))
}

/// Whose conversation is drawn: who speaks in it, who asked when that is not
/// the person, and the pane its files open beside.
pub(super) struct Whose<'a> {
    pub(super) name: &'a str,
    pub(super) asked: Option<String>,
    pub(super) project: &'a std::path::Path,
    pub(super) pane: u32,
    pub(super) files: u32,
}

impl<'a> Whose<'a> {
    pub(super) fn own(name: &'a str, project: &'a std::path::Path, pane: u32) -> Self {
        Whose { name, asked: None, project, pane, files: pane }
    }
}

/// The subagent opened in place of a tab's agent: its head, and its own
/// conversation, read only.
pub(super) fn sub_agent(
    props: &PanesProps,
    tab: &SavedPaneTab,
    (client, s): (&ProjectClient, &Session),
) -> Option<(Element, Element)> {
    use crate::daemon::Then;
    let (number, id) = props.sub_agents.get(&(tab.project.clone(), tab.pane))?;
    let (root, pane) = (tab.project.as_path(), *number);
    let child = weft_core::side::child(s, id, crate::tree_view::now_millis())?;
    let blocks = match props.conversations.get(&(tab.project.clone(), pane)) {
        None => reading(client, Then::Conversation { pane }).into_iter().collect(),
        Some(items) => {
            let whose = Whose {
                name: &child.name.to_lowercase(),
                asked: Some(words::say("side.asked", &s.harness).to_uppercase()),
                project: root,
                pane,
                files: tab.pane,
            };
            let at = (child.works && client.lost.is_none(), client.zone);
            let (files, steps) = (props.files, props.unfolded_steps);
            let said = conversation_blocks(items, &whose, files, steps, at, Vec::new());
            reading(client, Then::Older { pane }).into_iter().chain(said).collect()
        }
    };
    Some((crate::side::head(client, s, &child), scrolls(root, pane, blocks)))
}

/// What is said in a conversation, as it is drawn: whose it is, the files it
/// names, and the clock's zone.
struct Said<'a> {
    whose: &'a Whose<'a>,
    files: &'a crate::files::Files,
    zone: i64,
}

impl Said<'_> {
    fn at(&self) -> (&std::path::Path, u32) {
        (self.whose.project, self.whose.pane)
    }

    /// A message of the person's.
    fn person(&self, item: &Item) -> Element {
        let text = item.text.as_deref().unwrap_or("");
        let clock = item.at.map_or_else(String::new, |at| when(at, self.zone));
        let sent = sent_of(item.sent.as_ref(), self.at(), &item.id, self.files);
        let by = self.whose.asked.as_deref();
        let with = with_files(&item.files, self.at(), self.files);
        person(text, &clock, sent, by, with, None).id(item.id.clone())
    }

    /// The agent's `nth` message; `speaks` when it is the last thing an agent
    /// that works said since it was asked, which has the circle that says so.
    fn agent(&self, item: &Item, nth: usize, speaks: bool) -> Element {
        let harness = self.whose.name;
        let layer = match nth {
            1 => format!("msg {harness}"),
            _ => format!("msg {harness} {nth}"),
        };
        let text = item.text.as_deref().unwrap_or("");
        let clock = item.at.map_or_else(String::new, |at| when(at, self.zone));
        let (name, colour) = match speaks {
            true => (format!("● {harness}"), palette::TEAL),
            false => (harness.to_string(), palette::TEXT),
        };
        div()
            .layer(layer)
            .id(item.id.clone())
            .self_stretch()
            .style("position", "relative")
            .flex_col()
            .gap(4)
            .style("padding", "4px 0 4px 16px")
            .child(edge_bar("left", 2, palette::LINE))
            .child(
                div()
                    .flex_row()
                    .gap(8)
                    .items_baseline()
                    .font_mono()
                    .font_size(11)
                    .child(span(name).font_weight(600).color(colour))
                    .child(span(clock).color(palette::DIM))
                    .child(div().flex_1())
                    .children((!text.is_empty()).then(|| copy_sign(text, self.files))),
            )
            .child(crate::markdown_view::message(text))
            .children(files_named(
                item,
                (self.whose.project, self.whose.files),
                self.files.unfolded.contains(&(
                    self.whose.project.to_path_buf(),
                    self.whose.files,
                    item.id.clone(),
                )),
                self.files.of(self.whose.project, self.whose.files).map(|v| v.file.path.as_str()),
            ))
    }
}

/// How each call came out, by its id, once it has.
fn outcomes_of(items: &[Item]) -> HashMap<&str, Option<bool>> {
    let outcomes = items.iter().filter(|item| item.kind == Kind::Outcome);
    outcomes.filter_map(|item| Some((item.call.as_deref()?, item.failed))).collect()
}

/// The conversation's blocks, in order.
pub(super) fn conversation_blocks(
    items: &[Item],
    whose: &Whose,
    files: &crate::files::Files,
    unfolded_steps: &HashSet<(PathBuf, u32, usize)>,
    (works, zone): (bool, i64),
    kept: Vec<(i64, Element)>,
) -> Vec<Element> {
    let (project, pane) = (whose.project, whose.pane);
    let said = Said { whose, files, zone };
    let mut kept = kept.into_iter().peekable();
    let mut chat_col = Vec::new();
    // What the person said since is not answered yet.
    let spoken = |it: &Item| matches!(it.kind, Kind::Agent | Kind::Person);
    let last_agent = items.iter().rposition(spoken).filter(|i| items[*i].kind == Kind::Agent);
    let outcomes = outcomes_of(items);

    let mut i = 0;
    let mut block_idx = 0usize;
    let mut agent_msg_count = 0usize;

    while i < items.len() {
        // What Weft keeps of it stands where it happened.
        while let Some(at) = items[i].at
            && let Some((_, el)) = kept.next_if(|(kept, _)| *kept <= at)
        {
            chat_col.push(el);
        }
        match items[i].kind {
            Kind::Person => {
                chat_col.push(said.person(&items[i]));
                i += 1;
            }
            Kind::Agent => {
                agent_msg_count += 1;
                let speaks = works && last_agent == Some(i);
                chat_col.push(said.agent(&items[i], agent_msg_count, speaks));
                i += 1;
            }
            Kind::Step => {
                let mut steps_group = Vec::new();
                while i < items.len() {
                    if items[i].kind == Kind::Step {
                        steps_group.push(&items[i]);
                        i += 1;
                    } else if items[i].kind == Kind::Outcome {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let is_open = unfolded_steps.contains(&(project.to_path_buf(), pane, block_idx));
                // Named by its last step: steps an older page adds go in before it.
                let last = steps_group.last().map(|s| s.id.clone()).unwrap_or_default();
                let block =
                    render_step_block(&steps_group, &outcomes, project, pane, block_idx, is_open);
                chat_col.push(block.id(last));
                block_idx += 1;
            }
            Kind::Outcome => {
                i += 1;
            }
        }
    }
    chat_col.extend(kept.map(|(_, el)| el));
    chat_col
}

/// The chips for the files an agent's message named, under its words.
pub(super) fn files_named(
    item: &Item,
    at: (&std::path::Path, u32),
    unfolded: bool,
    open: Option<&str>,
) -> Option<Element> {
    let refs: Vec<_> = item.refs.iter().collect();
    (!refs.is_empty()).then(|| {
        crate::files::chips(&refs, at, &item.id, unfolded, open).style("padding-top", "6px")
    })
}

pub(super) fn render_step_block(
    steps: &[&Item],
    outcomes: &HashMap<&str, Option<bool>>,
    project: &std::path::Path,
    pane: u32,
    block_idx: usize,
    is_open: bool,
) -> Element {
    let n = steps.len();
    let count_label = if n == 1 {
        words::word("web.steps.one").to_string()
    } else {
        words::fill("web.steps.many", &[("n", &n.to_string())])
    };
    let caret = if is_open { "▾" } else { "▸" };
    let toggle_act =
        PaneAct::ToggleSteps { project: project.to_path_buf(), pane, block: block_idx };

    let mut box_el = div()
        .layer(if is_open { "tool steps open" } else { "tool steps folded" })
        .on_release(toggle_act)
        .self_stretch()
        .style("position", "relative")
        .flex_col()
        .gap(4)
        .style("padding", "8px 14px 8px 16px")
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .child(edge_bar("left", 2, palette::TEAL))
        .font_mono()
        .font_size(12)
        .style("line-height", "18px");
    let line = div().self_stretch().color(palette::MUTED).style("white-space", "nowrap");
    let head = if is_open {
        line.style("padding", "0 0 4px 0")
            .border_bottom(palette::LINE)
            .text(format!("{caret} {count_label}"))
    } else {
        // Folded, it says what they were, as far as the line goes.
        let said = |s: &&Item| {
            let of = [s.tool.as_deref(), s.arg.as_deref()].into_iter().flatten();
            of.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
        };
        let all = steps.iter().map(said).collect::<Vec<_>>().join(", ");
        line.style("overflow", "hidden")
            .style("text-overflow", "ellipsis")
            .text(format!("{caret} {count_label} · {all}"))
    };
    box_el = box_el.child(head);

    if is_open {
        for s in steps {
            let tool = s.tool.as_deref().unwrap_or("Tool");
            let arg = s.arg.as_deref().unwrap_or("");
            let failed =
                s.call.as_deref().and_then(|c| outcomes.get(c).copied().flatten()).or(s.failed);
            let (badge, badge_color) = match failed {
                Some(true) => ("✗", palette::RED),
                Some(false) => ("✓", palette::TEAL),
                None if s.call.is_none() => ("·", palette::MUTED),
                None => (words::word("web.step.running"), palette::MUTED),
            };
            box_el = box_el.child(
                div()
                    .layer(format!("step {tool}"))
                    .flex_row()
                    .gap(12)
                    .items_baseline()
                    .child(div().shrink_0().color(badge_color).text(badge))
                    .child(div().w(64).shrink_0().color(palette::TEXT).text(tool))
                    .child(
                        div()
                            .flex_1()
                            .color(palette::MUTED)
                            .style("white-space", "nowrap")
                            .style("overflow", "hidden")
                            .style("text-overflow", "ellipsis")
                            .text(arg),
                    ),
            );
        }
    }

    box_el
}

/// The files the message field's `@` word lists, over the field and as wide
/// as it: each its name and its folder, the picked one marked.
pub(crate) fn file_list(found: &[&str], chosen: usize) -> Element {
    let list = div()
        .layer("file list")
        .flex_col()
        .pad(6, 0)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .children(found.iter().enumerate().map(|(i, path)| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let on = i == chosen;
            let row = div()
                .layer(format!("file {path}"))
                .on_click(PaneAct::PickFile(path.to_string()))
                .style("position", "relative")
                .flex_row()
                .items_baseline()
                .gap(10)
                .pad(6, 14)
                .style("white-space", "nowrap")
                .child(
                    div()
                        .font_size(13)
                        .font_weight(if on { 600 } else { 400 })
                        .color(palette::TEXT)
                        .text(name.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .font_mono()
                        .font_size(11)
                        .color(palette::DIM)
                        .style("overflow", "hidden")
                        .style("text-overflow", "ellipsis")
                        .text(folder.to_string()),
                );
            if on {
                row.bg(palette::SELECTED_BG).child(edge_bar("left", 3, palette::BLUE_BORDER))
            } else {
                row
            }
        }));
    // Over the field, 6 px above it.
    div()
        .style("position", "absolute")
        .style("bottom", "100%")
        .style("left", "0px")
        .style("right", "0px")
        .style("padding-bottom", "6px")
        .child(list)
}
