//! The 48 px top bar.

use weft_core::words;

use crate::action::{SheetAct, WindowAct};
use crate::gpui::{Element, div, img_el, palette, span, svg_el};

#[derive(Debug, Clone)]
pub struct HeaderProps {
    pub machine: String,
    pub sidebar_open: bool,
    /// How many notifications there are, and whether one asks: the bell's
    /// count and colour.
    pub notices: usize,
    pub asks: bool,
    /// The bell's Notifications are open.
    pub notices_open: bool,
    /// What the link to Weft on this machine is doing, while it is not up.
    pub link: Option<&'static str>,
    pub menu_open: bool,
    /// An agent or a page is in front: the list hides only beside one.
    pub agent: bool,
    /// Settings has the window: only the way back is here.
    pub settings: bool,
}

/// Render the top bar: the list's toggle, the woven mark, the machine, the
/// bell, and `☰`. Turbo shows on each agent's title, Updates in `☰`.
pub fn render_header(props: &HeaderProps) -> Element {
    let toggle_label = if props.sidebar_open {
        words::word("web.list.hide")
    } else {
        words::word("web.list.show")
    };
    let icon_color = if props.sidebar_open { palette::BLUE_BORDER } else { palette::DIM };
    let toggle_icon = div()
        .w(16)
        .h(13)
        .border(icon_color)
        .flex_row()
        .items_center()
        .style("overflow", "hidden")
        .child(
            div()
                .w(4)
                .style("height", "100%")
                .bg(if props.sidebar_open { palette::BLUE_BORDER } else { "transparent" })
                .border_right(icon_color),
        )
        .child(div().flex_1().style("height", "100%"));

    let toggle = div()
        .layer("the list's toggle")
        .role("button")
        .aria_label(toggle_label)
        .on_click(WindowAct::ToggleSidebar)
        .flex_row()
        .pad(6, 8)
        .items_center()
        .bg(if props.sidebar_open { palette::SELECTED_BG } else { palette::SURFACE })
        .border(if props.sidebar_open { palette::BLUE_BORDER } else { palette::LINE })
        .child(toggle_icon);

    // Weft's banner, as the web draws it.
    let brand = img_el("weft-banner").layer("brand").aria_label("Weft").w(76).h(24);

    let mut bar = div()
        .layer("header")
        .self_stretch()
        .h(48)
        .flex_row()
        .gap(12)
        .pad(0, 16)
        .items_center()
        .bg(palette::CANVAS)
        .border_bottom(palette::LINE)
        .children(props.agent.then_some(toggle))
        .child(brand)
        .child(div().flex_1().flex_row().items_center());

    if let Some(link) = props.link {
        // Still connecting: it breathes.
        bar = bar.child(
            div()
                .layer("link tag")
                .flex_row()
                .gap(8)
                .items_center()
                .pad(4, 10)
                .bg(palette::SURFACE)
                .border(palette::LINE)
                .font_mono()
                .font_size(11)
                .color(palette::MUTED)
                .child(crate::waiting::dot())
                .child(span(link)),
        );
    }
    if props.settings {
        return bar.child(
            div()
                .layer("settings back")
                .role("button")
                .on_click(SheetAct::Back)
                .pad(4, 0)
                .font_size(15)
                .color(palette::BLUE_BORDER)
                .text(words::word("settings.back")),
        );
    }
    bar = bar.child(bell(props.notices, props.asks, props.notices_open));

    bar.child(
        div()
            .layer("menu button")
            .role("button")
            .aria_label(words::word("menu"))
            .on_click(WindowAct::ToggleMenu)
            .pad(4, 8)
            .font_weight(600)
            .font_size(18)
            .text("☰"),
    )
}

/// The bell's drawing, stroked in `colour`.
fn bell_svg(colour: &str) -> String {
    format!(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" "##,
            r##"fill="none" stroke="{c}" stroke-width="1.5" stroke-linejoin="round" "##,
            r##"stroke-linecap="round"><path d="M4 11V7a4 4 0 0 1 8 0v4l1.2 1.5H2.8z"/>"##,
            r##"<path d="M6.5 14a1.5 1.5 0 0 0 3 0"/></svg>"##
        ),
        c = colour
    )
}

/// The bell: grey with no notification; with how many, amber while one asks
/// and blue when none does. Open, a ring round it. The count sits beside the bell, not in it: a
/// box's border is drawn over what it holds.
pub fn bell(count: usize, asks: bool, open: bool) -> Element {
    let (line, bg, stroke) = match (count, asks) {
        (0, _) => (palette::LINE, palette::SURFACE, palette::DIM),
        (_, true) => (palette::AMBER_BORDER, palette::AMBER_BG, palette::AMBER),
        (_, false) => (palette::BLUE_BORDER, palette::SURFACE, palette::BLUE_BORDER),
    };
    let mut bell = div()
        .layer("bell")
        .role("button")
        .aria_label(words::word("notice.title"))
        .on_click(WindowAct::ToggleNotices)
        .shrink_0()
        .style("position", "relative")
        .w(32)
        .h(32)
        .flex_row()
        .items_center()
        .justify_center()
        .bg(bg)
        .border(line)
        .child(svg_el(bell_svg(stroke)).w(16).h(16));
    if open {
        bell = bell.child(
            div()
                .layer("bell open")
                .style("position", "absolute")
                .style("top", "-4px")
                .style("left", "-4px")
                .w(38)
                .h(38)
                .border(if count > 0 { line } else { palette::LINE_HOVER }),
        );
    }
    let mut at = div().layer("bell at").shrink_0().style("position", "relative").child(bell);
    if count > 0 {
        at = at.child(
            div()
                .layer("bell count")
                .style("position", "absolute")
                .style("top", "-7px")
                .style("right", "-7px")
                .style("min-width", "16px")
                .h(16)
                .pad(0, 4)
                .flex_row()
                .items_center()
                .justify_center()
                .bg(line)
                .style("border-radius", format!("{}px", palette::RADIUS_CONTROL))
                .font_mono()
                .font_weight(600)
                .style("font-size", "10.5px")
                .style("line-height", "16px")
                .color(palette::CANVAS)
                .text(count.to_string()),
        );
    }
    at
}
