//! The pieces every screen is built from: buttons, a sheet's frame, a
//! section's label, a list of rows, a bar along the window's foot, and the
//! colour of a mark.

use weft_core::words;

use crate::action::{Action, SheetAct};
use crate::gpui::{Element, div, palette};
use crate::icons::{Icon, icon};

/// What a button is for, which says how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// The act the screen is for.
    Primary,
    Plain,
    /// Leaving without acting.
    Quiet,
    /// An act that stops or removes something.
    Warn,
    /// Stopping what the person may not have meant to.
    Danger,
}

/// How large a button is: in a sheet's foot, in the 56 px bar, or in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Sheet,
    Bar,
    Row,
}

pub fn button(
    layer: impl Into<String>,
    label: impl Into<String>,
    action: impl Into<Action>,
    tone: Tone,
    size: Size,
) -> Element {
    let (v, h, font) = match size {
        Size::Sheet => (7, 18, 13),
        Size::Bar => (7, 16, 13),
        Size::Row => (5, 12, 12),
    };
    let (bg, line, text) = match tone {
        Tone::Primary => (palette::BLUE, palette::BLUE_BORDER, palette::CANVAS),
        Tone::Plain => (palette::SURFACE, palette::LINE, palette::TEXT),
        Tone::Quiet => (palette::SURFACE, palette::LINE, palette::MUTED),
        Tone::Warn => (palette::SURFACE, palette::AMBER, palette::AMBER),
        Tone::Danger => (palette::RED_BG, palette::RED, palette::RED),
    };
    div()
        .layer(layer)
        .on_click(action)
        .shrink_0()
        .pad(v, h)
        .bg(bg)
        .border(line)
        .font_weight(600)
        .font_size(font)
        .style("line-height", "18px")
        .color(text)
        .text(label)
}

/// A sign alone, 34 px square, with nothing around it: ✕, the pencil. `says`
/// is what it does, for who hears it.
pub fn icon_only(layer: impl Into<String>, which: Icon, says: &str) -> Element {
    div()
        .layer(layer)
        .aria_label(says)
        .w(34)
        .h(34)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon(which, palette::MUTED))
}

/// These words, to the clipboard: for a moment after, that they are there.
pub fn copy_button(text: &str, copied: Option<&str>) -> Element {
    let (sign, said, ink) = match copied == Some(text) {
        true => (Icon::Check, "copied", palette::TEAL),
        false => (Icon::Copy, "copy", palette::MUTED),
    };
    div()
        .layer("btn Copy")
        .role("button")
        .aria_label(words::word(said))
        .on_click(crate::action::WindowAct::Copy(text.to_string()))
        .w(26)
        .h(22)
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon(sign, ink).w(14).h(14))
}

/// A note over a page, until it is put away: its sign, what happened, and
/// what to know of it.
pub fn note_over(
    layer: &str,
    sign: Element,
    what: &str,
    why: &str,
    seen: impl Into<crate::action::Action>,
) -> Element {
    let said = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .child(div().font_size(13).style("line-height", "19px").text(what))
        .child(div().font_size(12).color(palette::MUTED).text(why));
    let close = icon_only(format!("btn Close {layer}"), Icon::Close, words::word("act.close"));
    div()
        .layer(layer)
        .self_stretch()
        .shrink_0()
        .flex_row()
        .items_center()
        .gap(10)
        .pad(8, 20)
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(sign)
        .child(said)
        .child(close.on_click(seen))
}

/// A sheet's Close.
pub fn close_button() -> Element {
    button("btn Close", words::word("act.close"), SheetAct::Back, Tone::Plain, Size::Sheet)
}

/// A sheet: its head, its body, which scrolls, and its foot of acts.
pub fn sheet(layer: &str, head: Element, body: Element, foot: Element) -> Element {
    div()
        .layer(layer)
        .flex_1()
        .self_stretch()
        .flex_col()
        .items_start()
        .child(head)
        .child(body)
        .child(foot)
}

/// A sheet's head: its title, and what it says beside it.
pub fn sheet_head(title: impl Into<String>, aside: Option<(String, &str)>) -> Element {
    let title = div().font_weight(600).font_size(16).text(title);
    let mut head = div()
        .self_stretch()
        .flex_row()
        .gap(8)
        .pad(12, 20)
        .items_baseline()
        .border_bottom(palette::LINE)
        // An aside sits on the right; with none, what follows sits beside the title.
        .child(if aside.is_some() { title.flex_1() } else { title });
    if let Some((text, colour)) = aside {
        head = head.child(div().font_size(13).color(colour).text(text));
    }
    head
}

/// A page's head on two lines: its title with how it stands on the right,
/// then what it is of.
pub fn page_head(title: impl Into<String>, stands: (String, &str), of: String) -> Element {
    let (said, colour) = stands;
    let title = div().flex_1().font_weight(600).font_size(18).text(title);
    let said = div().shrink_0().font_mono().font_size(12).color(colour).text(said);
    div()
        .self_stretch()
        .shrink_0()
        .flex_col()
        .gap(4)
        .style("padding", "16px 20px 12px 20px")
        .border_bottom(palette::LINE)
        .child(div().self_stretch().flex_row().gap(10).items_baseline().child(title).child(said))
        .child(div().font_size(12).color(palette::MUTED).text(of))
}

/// The head of a page of a team's: its title with how it stands beside it,
/// its mark the larger, its ✕ at the far end, then what it is of.
pub fn team_page_head(
    title: impl Into<String>,
    (said, colour): (String, &'static str),
    of: String,
    close: impl Into<Action>,
) -> Element {
    let (mark, said) = match said.split_once(' ') {
        Some((mark, rest)) if mark.chars().count() == 1 && !mark.is_ascii() => (Some(mark), rest),
        _ => (None, said.as_str()),
    };
    let stands = div()
        .layer("stands")
        .shrink_0()
        .flex_row()
        .gap(4)
        .items_baseline()
        .font_size(14)
        .font_weight(600)
        .color(colour)
        .children(mark.map(|m| div().font_size(17).text(m.to_string())))
        .child(div().text(said.to_string()));
    let title = div()
        .style("min-width", "0px")
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .font_weight(600)
        .font_size(18)
        .text(title);
    let close = icon_only("btn Close", Icon::Close, words::word("team.close")).on_click(close);
    let row = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .child(title)
        .child(stands)
        .child(div().flex_1())
        .child(close);
    div()
        .self_stretch()
        .shrink_0()
        .flex_col()
        .gap(4)
        .style("padding", "16px 20px 12px 20px")
        .border_bottom(palette::LINE)
        .child(row)
        .child(div().font_size(12).color(palette::MUTED).text(of))
}

/// A sheet's body: a column that scrolls.
pub fn sheet_body() -> Element {
    div()
        .layer("sheet body")
        .self_stretch()
        .flex_1()
        .flex_col()
        .style("overflow-y", "auto")
        .gap(12)
        .pad(18, 20)
        .items_start()
}

/// A sheet's foot: its acts, with room between those on the left and the right.
pub fn sheet_foot(left: Vec<Element>, right: Vec<Element>) -> Element {
    div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .pad(10, 20)
        .items_center()
        .border_top(palette::LINE)
        .children(left)
        .child(div().flex_1())
        .children(right)
}

/// A section's name, in the eyebrow's capitals.
pub fn section_label(text: impl Into<String>) -> Element {
    div()
        .font_mono()
        .font_weight(600)
        .font_size(11)
        .color(palette::DIM)
        .text(text.into().to_uppercase())
}

/// A plain line of the sheet's prose, which wraps.
pub fn note(text: impl Into<String>, colour: &str) -> Element {
    div().self_stretch().font_size(13).color(colour).text(text)
}

/// Rows in a box, a line between each.
pub fn row_list(rows: Vec<Element>) -> Element {
    let n = rows.len();
    let mut list = div().self_stretch().flex_col().bg(palette::SURFACE).border(palette::LINE);
    for (i, row) in rows.into_iter().enumerate() {
        list = list.child(if i + 1 < n { row.border_bottom(palette::LINE) } else { row });
    }
    list
}

/// One row of a list.
pub fn list_row() -> Element {
    div().self_stretch().flex_row().gap(10).pad(10, 14).items_center()
}

/// One choice of a list that opens over what it is for.
#[derive(Debug, Clone)]
pub struct PickRow {
    pub name: String,
    /// What is faint at its right: `this session’s`.
    pub note: String,
    pub picked: bool,
    /// None for one that can't be picked.
    pub act: Option<Action>,
}

/// A list of choices, the one picked in view: its head, when it has one.
pub fn pick_list(head: Option<String>, wide: u32, rows: Vec<PickRow>) -> Element {
    let at = rows.iter().position(|r| r.picked);
    let skip = usize::from(head.is_some());
    let head = head.map(|h| {
        div()
            .shrink_0()
            .style("padding", "10px 12px 4px 12px")
            .font_mono()
            .font_size(11)
            .font_weight(600)
            .color(palette::DIM)
            .text(h.to_uppercase())
    });
    div()
        .layer("pick list")
        .w(wide)
        .flex_col()
        .style("padding", "4px 0 6px 0")
        .bg(palette::SURFACE)
        .border(palette::BLUE_BORDER)
        .panel_corners()
        .style("max-height", "320px")
        .style("overflow-y", "auto")
        .shows(at.map_or(0, |at| at + skip))
        .children(head)
        .children(choices(rows))
}

/// The choices alone, in a list that scrolls to the one picked.
pub fn pick_rows(rows: Vec<PickRow>) -> Element {
    let at = rows.iter().position(|r| r.picked).unwrap_or_default();
    let list = div().self_stretch().flex_col().style("overflow-y", "auto");
    list.shows(at).children(choices(rows))
}

fn choices(rows: Vec<PickRow>) -> impl Iterator<Item = Element> {
    rows.into_iter().map(|r| {
        let mut row = div()
            .layer(format!("pick {}", r.name))
            .self_stretch()
            .shrink_0()
            .flex_row()
            .items_center()
            .gap(8)
            .pad(8, 12)
            .font_size(14)
            .style("line-height", "17px")
            .child(div().flex_1().text(r.name));
        if !r.note.is_empty() {
            row = row.child(div().shrink_0().font_size(12).color(palette::MUTED).text(r.note));
        }
        if r.picked {
            let tick = div().shrink_0().color(palette::BLUE_BORDER).text("✓");
            row = row.bg(palette::SELECTED_BG).color(palette::BLUE_BORDER).child(tick);
        }
        match r.act {
            Some(act) => row.on_click(act),
            None => row.style("opacity", "0.45"),
        }
    })
}

/// A verdict's colour.
pub fn report_colour(report: &weft_core::ledger::Report) -> &'static str {
    let found = report.faults + report.cannot_settle + report.against_decisions;
    if found == 0 { palette::TEAL } else { palette::AMBER }
}

/// A bar along the window's foot that asks something: its line on top in
/// `accent`.
pub fn asking_bar(layer: &str, accent: &str) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .flex_col()
        .gap(8)
        .pad(14, 20)
        .items_start()
        .bg(palette::SURFACE_ALT)
        .style("border-top", format!("2px solid {accent}"))
}

/// The acts of an asking bar, at its right.
pub fn bar_acts(acts: Vec<Element>) -> Element {
    div().self_stretch().flex_row().gap(10).items_center().child(div().flex_1()).children(acts)
}

/// A rule of the project an item or a question names: a line down its left,
/// its file faint in mono, then its words in quotes.
pub fn rule_block(label: &str, quote: &str) -> Element {
    div()
        .layer("the rule")
        .self_stretch()
        .flex_col()
        .gap(2)
        .style("padding", "2px 0 2px 14px")
        .style("border-left", format!("2px solid {}", palette::LINE))
        .child(
            div()
                .layer("rule file")
                .font_mono()
                .font_size(12)
                .color(palette::DIM)
                .text(label.to_string()),
        )
        .child(
            div()
                .layer("rule quote")
                .font_size(14)
                .color(palette::MUTED)
                .text(format!("“{quote}”")),
        )
}

/// Runs that set each of `names` in mono, where `said` holds it: file names
/// in a sentence.
pub fn mono_runs(
    said: &str,
    names: &[String],
    colour: Option<&'static str>,
) -> Vec<(std::ops::Range<usize>, crate::gpui::Run)> {
    let mut runs: Vec<(std::ops::Range<usize>, crate::gpui::Run)> = Vec::new();
    for name in names.iter().filter(|n| !n.is_empty()) {
        let taken = |at: usize| runs.iter().any(|(r, _)| r.contains(&at));
        if let Some((at, _)) = said.match_indices(name.as_str()).find(|(at, _)| !taken(*at)) {
            let run = crate::gpui::Run { mono: true, color: colour, ..Default::default() };
            runs.push((at..at + name.len(), run));
        }
    }
    runs.sort_by_key(|(r, _)| r.start);
    runs
}
