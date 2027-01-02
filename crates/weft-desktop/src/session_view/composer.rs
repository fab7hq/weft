//! The message field: its text, files, step, model and microphone.

use super::*;

/// What the message field shows of speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speech {
    Ready,
    /// Another message's last words are still to come, or the language is.
    Busy,
    Listening,
    /// The person has stopped, and the last words are still to come.
    Reading,
}

/// What an id of the app's is called.
pub(super) fn called<'a>(all: &'a [Named], id: &'a str) -> &'a str {
    all.iter().find(|n| n.id == id).map_or(id, |n| n.name.as_str())
}

/// What the message field shows, worked out before it is drawn.
struct Field<'a> {
    /// Its question is answered first: until then its field takes nothing, and
    /// its turn can be stopped.
    asks: bool,
    /// The person speaks, or their last words are still to come. What is said
    /// is read before it goes; a turn that runs can still be stopped once the
    /// person has.
    speaks: bool,
    model: &'a str,
    effort: Option<&'a str>,
    /// The words take the width.
    tall: bool,
}

impl<'a> Field<'a> {
    fn of(f: &'a Foot) -> Self {
        let s = f.session;
        let model = called(&s.models, &s.model);
        let effort = s.effort.as_deref().filter(|_| !s.efforts.is_empty());
        let effort = effort.map(|e| called(&s.efforts, e));
        let speaks = matches!(f.speech, Some(Speech::Listening | Speech::Reading));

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
        Field { asks: !s.asks.is_empty(), speaks, model, effort, tall }
    }
}

/// The message field: one box with a file, the words, the model with its
/// effort, and one button. One line at rest; the words take the width once
/// they need it, and always in a narrow pane.
pub(super) fn composer(f: &Foot) -> Element {
    let shown = Field::of(f);
    let Field { asks, speaks, .. } = shown;
    let left = div()
        .shrink_0()
        .flex_row()
        .items_center()
        .child(match f.step {
            Some(step) => step_picked(f, step, asks),
            None => ring_key(f, asks),
        })
        .child(add_key(asks));
    let row = div().self_stretch().flex_row().items_center().gap(4).child(left);
    // A draft stays in the field: why it cannot go is said beside the button.
    let beside = match asks && !f.draft.is_empty() {
        true => div()
            .layer("answer first")
            .shrink_0()
            .style("padding-right", "6px")
            .font_size(13)
            .color(palette::MUTED)
            .text(say("composer.answer_first", &f.session.harness)),
        false => model_key(f, &shown),
    };
    let mic = f.speech.filter(|_| f.connected || speaks).map(|s| microphone(f, s, asks));
    let send = send_key(f, &shown);
    let field = words_field(f, asks);

    let body = div()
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
    let body = if shown.tall {
        let words = div().self_stretch().flex_col().style("padding", "7px 9px 8px");
        body.child(words.child(field))
            .child(row.child(div().flex_1()).child(beside).children(mic).child(send))
    } else {
        let words = div().flex_1().flex_col().style("min-width", "0").pad(0, 6);
        let row = row.child(words.child(field)).child(beside.shrink_0());
        body.child(row.children(mic).child(send))
    };
    let body = body.children(f.files.clone().filter(|_| !asks));
    let body = match f.menu.filter(|_| !asks) {
        Some(FootMenu::Model) => body.child(model_panel(f)),
        Some(FootMenu::Ring) => body.child(ring(f)),
        Some(FootMenu::NoMic) => body.children(f.no_mic.map(no_mic)),
        _ => body,
    };
    column(div().flex_col().style("padding", "6px 0 14px").child(body))
}

/// The words being typed; while something is asked, that it is answered
/// first.
fn words_field(f: &Foot, asks: bool) -> Element {
    let s = f.session;
    let field = match asks {
        true => {
            div().layer("message field off").color(palette::MUTED).text(match f.draft.is_empty() {
                true => say("composer.answer_first", &s.harness),
                false => f.draft.to_string(),
            })
        }
        false => {
            let to = match f.coach_of {
                Some(team) => format!("{team} · {}", word("team.coach_name")),
                // A title Weft shortened ends as the words here do: once.
                None => f.called.trim_end_matches('…').to_string(),
            };
            input_el(Focus::Message)
                .placeholder(fill("composer.placeholder", &[("to", &to)]))
                .color(palette::TEXT)
                .text(f.draft.to_string())
        }
    };
    field.self_stretch().font_size(14).style("line-height", "20px")
}

/// The model, its effort and how full the session is, which open their panel.
fn model_key(f: &Foot, shown: &Field) -> Element {
    let s = f.session;
    let filled = uses::filled(s).map(|n| fill("uses.percent", &[("n", &n.to_string())]));
    let place = div().flex_row().style("min-width", "0").style("padding-right", "6px");
    let place = if shown.asks { place.style("opacity", "0.45") } else { place };
    if shown.model.is_empty() && filled.is_none() {
        return place;
    }
    let open = f.menu == Some(FootMenu::Model);
    let ink = |rest| if open { palette::BLUE_BORDER } else { rest };
    let small = |said: String| div().shrink_0().color(ink(palette::MUTED)).text(said);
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
        .child(crate::tree_view::line(shown.model).color(ink(palette::TEXT)))
        .children(shown.effort.map(|e| small(e.to_string())))
        .children(filled.map(small));
    let el = if open { el.bg(palette::SELECTED_BG) } else { el };
    let filled_or_limited =
        uses::filled(s).is_some() || !uses::limits(&s.limits, f.now, f.zone).is_empty();
    // An app that says no more has its model by name, not to be changed.
    let more =
        !s.models.is_empty() || (s.effort.is_some() && s.efforts.len() > 1) || filled_or_limited;
    place.child(match more && f.connected && !shown.asks {
        true => el.role("button").on_click(f.does(SessionAct::Menu(FootMenu::Model))),
        false => el,
    })
}

/// The one button: Send, or Stop while a turn runs and nothing is written.
fn send_key(f: &Foot, shown: &Field) -> Element {
    let s = f.session;
    let works = s.turn == Some(true) && !s.needs_you();
    let empty = f.draft.trim().is_empty() && f.added.is_empty();
    if (shown.asks || (works && empty && !shown.speaks)) && f.connected {
        return running(word("session.stop_turn"), f.does(SessionAct::Stop));
    }
    let ready = f.added.iter().all(|a| a.file.is_some());
    let ink = (palette::CANVAS, palette::BLUE, palette::BLUE_BORDER);
    let act =
        (f.connected && ready && !shown.asks && !shown.speaks).then_some(PaneAct::SendMessage);
    off_unless(key(Icon::Play, word("composer.send"), ink), act)
}

/// The steps' button, which opens their ring and closes it.
fn ring_key(f: &Foot, asks: bool) -> Element {
    let open = f.menu == Some(FootMenu::Ring);
    let el = div()
        .layer("steps")
        .role("button")
        .aria_label(word(if open { "steps.close" } else { "steps.title" }))
        .w(34)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .child(if open { icon(Icon::Close, palette::MUTED) } else { small_ring() });
    off_unless(el, (!asks).then(|| f.does(SessionAct::Menu(FootMenu::Ring))))
}

/// The step picked for the message, in the ring's place: a press takes it off,
/// and under the pointer it says so.
fn step_picked(f: &Foot, step: Step, asks: bool) -> Element {
    let colour = step_colour(step);
    let over = || div().style("position", "absolute").style("left", "0px").style("top", "0px");
    let tint = over()
        .style("width", "100%")
        .style("height", "100%")
        .style("border-radius", format!("{}px", palette::RADIUS_CONTROL))
        .bg(colour)
        .style("opacity", "0.18");
    let sign = div()
        .style("position", "relative")
        .w(16)
        .h(16)
        .shrink_0()
        .child(over().w(16).h(16).off_point().child(step_sign(step)))
        .child(over().w(16).h(16).on_point().child(icon(Icon::Close, colour)));
    let el = div()
        .layer("step picked")
        .role("button")
        .aria_label(fill("steps.off", &[("step", step.name())]))
        .points()
        .style("position", "relative")
        .h(30)
        .shrink_0()
        .style("padding", "0 12px 0 9px")
        .style("margin", "0 2px")
        .flex_row()
        .items_center()
        .gap(7)
        .font_size(13)
        .font_weight(500)
        .color(colour)
        .child(tint)
        .child(sign)
        .child(div().text(step.name()));
    off_unless(el, (!asks).then(|| f.does(SessionAct::Step(None))))
}

/// A step's sign, in its colour.
fn step_sign(step: Step) -> Element {
    let (ink, sign) = (step_colour(step), SIGNS[place(step)]);
    svg_el(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="{ink}" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">{sign}</svg>"#
    ))
    .w(16)
    .h(16)
    .shrink_0()
}

/// The button that adds a file.
fn add_key(asks: bool) -> Element {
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
    off_unless(add, (!asks).then_some(PaneAct::AttachFile))
}

/// The microphone, and while the person speaks a wave in its place: a press
/// on it ends what they say.
pub(super) fn microphone(f: &Foot, speech: Speech, asks: bool) -> Element {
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
pub(super) fn no_mic(why: No) -> Element {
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
pub(super) fn added(f: &Foot) -> Element {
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

pub(super) fn place(step: Step) -> usize {
    STEPS.iter().position(|s| *s == step).unwrap_or_default()
}

/// A point of a circle about `c`, at an angle from its right, clockwise.
pub(super) fn point(c: f32, r: f32, degrees: f32) -> String {
    let (sin, cos) = degrees.to_radians().sin_cos();
    format!("{:.2} {:.2}", c + r * cos, c + r * sin)
}

/// What each step is known by, in `STEPS`' order.
const SIGNS: [&str; 4] = [
    r#"<path d="M8 1.8a4.3 4.3 0 0 0-2.4 7.9V11h4.800V9.7A4.3 4.3 0 0 0 8 1.8zM6.2 13.6h3.6"/>"#,
    r#"<path d="M3 4h1M3 8h1M3 12h1M6.5 4H13M6.5 8H13M6.5 12H10.5"/>"#,
    r#"<path d="M1.5 8c2.2-2.6 4.3-3.6 6.5-3.6S12.3 5.4 14.5 8c-2.2 2.6-4.3 3.6-6.5 3.6S3.7 10.600 1.5 8zM5.5 8h5"/>"#,
    r#"<circle cx="7" cy="7" r="4.3"/><path d="M10.2 10.2L13.7 13.7"/>"#,
];

/// The ring as its button has it: four arcs.
pub(super) fn small_ring() -> Element {
    let arcs = (0..STEPS.len()).map(|i| {
        let turn = 90.0 * i as f32;
        let (from, to) = (point(11.0, 7.6, turn - 122.0), point(11.0, 7.6, turn - 58.0));
        format!(r#"<path d="M{from}A7.6 7.6 0 0 1 {to}" stroke="{}"/>"#, palette::MUTED)
    });
    let arcs: String = arcs.collect();
    svg_el(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22" fill="none" stroke-width="4">{arcs}</svg>"#
    ))
    .w(22)
    .h(22)
    .shrink_0()
}

/// The ring over the field's button: a part for each step with its sign. A
/// press picks it and closes the ring.
pub(super) fn ring(f: &Foot) -> Element {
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
        let sign = SIGNS[i];
        format!(
            r#"<path d="{edge}" fill="{colour}" fill-opacity=".13"/><g transform="translate({x:.1} {y:.1}) scale(1.125)" stroke="{colour}" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">{sign}</g>"#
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
            .role("button")
            .aria_label(step.name())
            .on_click(f.does(SessionAct::Step(Some(*step))))
            .style("position", "absolute")
            .style("left", format!("{x}px"))
            .style("top", format!("{y}px"))
            .w(w)
            .h(h)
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
                .children(keys),
        )
}

/// Over the field: the app's own models, the model's efforts, and what is
/// used. A part its app does not tell is left out.
pub(super) fn model_panel(f: &Foot) -> Element {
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
    if let Some(full) = uses::conversation(s) {
        parts.push(heading(word("composer.context").into(), parts.is_empty()));
        parts.push(used(&full, LINE).style("padding", "5px 12px"));
    }
    let groups = uses::limits(&s.limits, f.now, f.zone);
    if !groups.is_empty() {
        let first = parts.is_empty();
        let heading = heading(word("composer.limits").into(), first);
        parts.push(if first { heading } else { heading.style("margin-top", "7px") });
    }
    for g in &groups {
        parts.extend(g.name.as_deref().map(|n| group_name(n).style("padding", "5px 12px 1px")));
        parts.extend(g.limits.iter().map(|u| used(u, LINE).style("padding", "5px 12px")));
    }
    let panel = div()
        .layer("model panel")
        .w(PANEL)
        .flex_col()
        .style("padding", "4px 0 12px 0")
        .style("max-height", format!("{}px", f.above))
        .style("overflow-y", "auto")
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
pub(super) const PANEL: u32 = 300;

pub(super) const LINE: u32 = PANEL - 2 - 2 * 12;

/// A slider with the model's own levels, the least first as its app lists
/// them: it moves as it is dragged and the level is picked as it is let go.
pub(super) fn efforts(f: &Foot) -> Element {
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

/// The models that share the limits under it.
pub(crate) fn group_name(name: &str) -> Element {
    let el = div().self_stretch().shrink_0().font_size(12).style("line-height", "17px");
    el.color(palette::MUTED).text(name)
}

/// A line of what is used or left, `width` wide with its bar; no bar when how
/// much is not known.
pub(crate) fn used(u: &uses::Use, width: u32) -> Element {
    let bar = |w: u32, colour| div().w(w).h(4).bg(colour).style("border-radius", "2px");
    let said = div()
        .self_stretch()
        .flex_row()
        .justify_between()
        .gap(10)
        .child(crate::tree_view::line(&u.name).style("min-width", "0"))
        .child(div().shrink_0().color(palette::MUTED).text(&u.said));
    let full = u.percent.map(|n| bar(width * u32::from(n) / 100, palette::BLUE_BORDER));
    div()
        .layer(format!("used {}", u.name))
        .self_stretch()
        .shrink_0()
        .flex_col()
        .gap(5)
        .font_size(13)
        .style("line-height", "17px")
        .child(said)
        .children(full.map(|full| bar(width, palette::LINE).child(full)))
}
