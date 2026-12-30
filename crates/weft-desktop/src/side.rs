//! The side pane: what an agent has running, beside its conversation.

use weft_core::session::Session;
use weft_core::side::{Child, Row, Tone, groups, runs_in};
use weft_core::words::{fill, word};

use crate::action::{PaneAct, SessionAct};
use crate::daemon::ProjectClient;
use crate::gpui::{Element, div, edge_bar, palette, span};
use crate::icons::{Icon, icon};
use crate::session_view::session_act;
use crate::tree_view::{line, now_millis};
use crate::ui::{icon_only, section_label};

pub const WIDTH: u32 = 300;
/// A pane narrower than this has it over the conversation.
pub const FITS: f32 = 600.0;

/// How wide its button is: the count stands beside the sign.
pub fn button_width(s: &Session) -> u32 {
    match runs_in(s) {
        0 => 34,
        n => 40 + 9 * n.to_string().len() as u32,
    }
}

/// Its button, with the number of things that run now.
pub fn button(group: usize, s: &Session, open: bool) -> Element {
    let n = runs_in(s);
    let name = match n {
        0 => word("side.open").to_string(),
        n => fill("side.open_n", &[("n", &n.to_string())]),
    };
    let ink = if open { palette::BLUE_BORDER } else { palette::TEXT };
    let count =
        (n > 0).then(|| span(n.to_string()).font_size(13).font_weight(500).color(palette::TEAL));
    let el = div()
        .layer("side pane button")
        .role("button")
        .aria_label(name)
        .on_click(PaneAct::ToggleSide(group))
        .w(button_width(s))
        .h(34)
        .shrink_0()
        .flex_row()
        .gap(6)
        .items_center()
        .justify_center()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(icon(Icon::Side, ink))
        .children(count);
    if open { el.bg(palette::SELECTED_BG).border(palette::BLUE_BORDER) } else { el }
}

/// The pane itself, as tall as the conversation it stands beside.
/// `open`: the subagent whose conversation shows.
pub fn render(client: &ProjectClient, s: &Session, open: Option<&str>) -> Element {
    let groups = groups(s, now_millis(), client.zone);
    let none = groups
        .is_empty()
        .then(|| div().pad(14, 14).font_size(13).color(palette::MUTED).text(word("side.none")));
    let parts = groups.into_iter().flat_map(|g| {
        let head = div()
            .self_stretch()
            .shrink_0()
            .style("padding", "14px 14px 5px 14px")
            .child(section_label(g.title));
        let stops = client.is_connected();
        let rows: Vec<Element> = g.rows.iter().map(|r| row(client, s, r, stops, open)).collect();
        std::iter::once(head).chain(rows)
    });
    div()
        .layer("side pane")
        .id(crate::panes_view::conversation_id(&client.root, s.pane))
        .self_stretch()
        .shrink_0()
        .w(WIDTH)
        .flex_col()
        .style("overflow-y", "auto")
        .bg(palette::SURFACE_ALT)
        .border_left(palette::LINE)
        .children(none)
        .children(parts)
}

fn row(
    client: &ProjectClient,
    s: &Session,
    r: &Row,
    connected: bool,
    open: Option<&str>,
) -> Element {
    let ink = match r.tone {
        Tone::Plain => palette::MUTED,
        Tone::Works => palette::TEAL,
        Tone::Waits => palette::ORANGE,
        Tone::Failed => palette::RED,
    };
    let tall = "18px";
    let name = line(&r.name).flex_1().style("min-width", "0").style("line-height", tall);
    let name = if r.code { name.font_mono().font_size(12) } else { name.font_size(13) };
    let time = (!r.time.is_empty()).then(|| {
        let el = div().shrink_0().font_size(12).color(palette::DIM);
        el.style("line-height", tall).style("padding-right", "4px").text(&r.time)
    });
    let under = (!r.under.is_empty()).then(|| {
        let el = line(&r.under).self_stretch().style("min-width", "0");
        el.style("line-height", tall).font_size(12).color(palette::MUTED)
    });
    let words = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .child(div().self_stretch().flex_row().gap(8).child(name).children(time))
        .children(under);
    let stop = r.stop.as_ref().map(|id| {
        let name = fill("side.stop", &[("name", &r.name)]);
        let el = icon_only(format!("stop {}", r.name), Icon::Stop, &name).role("button");
        match connected {
            true => el.on_click(session_act(&client.root, s.pane, SessionAct::StopOne(id.clone()))),
            false => el.style("opacity", "0.45"),
        }
    });
    let words = div()
        .flex_1()
        .style("min-width", "0")
        .flex_row()
        .items_start()
        .gap(8)
        .child(
            div().w(14).shrink_0().font_size(11).style("line-height", tall).color(ink).text(r.mark),
        )
        .child(words);
    let row = div()
        .layer(format!("side row {}", r.name))
        .self_stretch()
        .shrink_0()
        .flex_row()
        .gap(8)
        .items_center()
        .style("min-height", "34px")
        .style("padding", "5px 8px 5px 14px")
        .border_bottom(palette::LINE)
        .child(words)
        .children(stop);
    // A subagent's row opens its conversation.
    let Some(id) = &r.agent else { return row };
    let act = session_act(&client.root, s.pane, SessionAct::SubAgent(Some(id.clone())));
    let row = row.role("button").on_click(act);
    if open != Some(id.as_str()) {
        return row;
    }
    row.style("position", "relative").bg(palette::SELECTED_BG).child(edge_bar(
        "left",
        3,
        palette::BLUE_BORDER,
    ))
}

/// Over a subagent's conversation: the way back to its agent's, what it is
/// called and how it stands.
pub fn head(client: &ProjectClient, s: &Session, child: &Child) -> Element {
    div()
        .layer("sub agent head")
        .self_stretch()
        .shrink_0()
        .h(42)
        .pad(0, 16)
        .flex_row()
        .items_center()
        .gap(12)
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(
            div()
                .layer("back to its agent")
                .role("button")
                .on_click(session_act(&client.root, s.pane, SessionAct::SubAgent(None)))
                .shrink_0()
                .font_size(13)
                .color(palette::BLUE_BORDER)
                .text(format!("‹ {}", s.harness)),
        )
        .child(line(&child.name).style("min-width", "0").font_size(14).font_weight(600))
        .child(div().shrink_0().font_size(12).color(palette::MUTED).text(&child.said))
}

/// Why the terminal does not open now, under its button: what would end, and
/// the way to see it. `right` is how far its edge is from the pane's.
pub fn terminal_waits(group: usize, said: String, right: u32) -> Element {
    div()
        .layer("terminal waits")
        .style("position", "absolute")
        .style("top", "42px")
        .style("right", format!("{right}px"))
        .w(250)
        .pad(10, 12)
        .flex_col()
        .gap(4)
        .bg(palette::SURFACE)
        .border(palette::LINE_HOVER)
        .panel_corners()
        .font_size(13)
        .style("line-height", "19px")
        .child(div().self_stretch().text(said))
        .child(
            div()
                .layer("btn Show what is running")
                .role("button")
                .on_click(PaneAct::ShowSide(group))
                .color(palette::BLUE_BORDER)
                .text(word("side.show")),
        )
}
