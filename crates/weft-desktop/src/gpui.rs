//! The declarative element tree the views build and the window draws, and
//! the guideline's palette.

use std::path::{Path, PathBuf};

use crate::action::{Action, Focus};

/// The design guideline's tokens (`tokens.css`, from Toile's `weft`).
pub mod palette {
    pub const CANVAS: &str = "#090d16";
    pub const SURFACE: &str = "#101726";
    pub const SURFACE_ALT: &str = "#0b111d";
    pub const TERMINAL_BG: &str = "#05080f";
    pub const SELECTED_BG: &str = "#16233a";
    /// What lies under words a person picked.
    pub const PICKED: &str = "#2e4c76";
    /// What lies under an open list.
    pub const SCRIM: &str = "#090d168c";
    pub const TITLEBAR_BG: &str = "#151b28";
    pub const LINE: &str = "#253550";
    pub const LINE_HOVER: &str = "#3a4a66";
    pub const TEXT: &str = "#f1f3f7";
    pub const MUTED: &str = "#a2adbd";
    pub const DIM: &str = "#6e7b8f";
    pub const AMBER: &str = "#edbb5b";
    pub const AMBER_BORDER: &str = "#d29922";
    pub const AMBER_BG: &str = "#2a2011";
    pub const ORANGE: &str = "#f0883e";
    pub const TEAL: &str = "#39c5bb";
    pub const TEAL_BG: &str = "#0c2628";
    pub const BLUE: &str = "#388bfd";
    pub const BLUE_BORDER: &str = "#58a6ff";
    pub const RED: &str = "#f85149";
    pub const RED_BG: &str = "#2d1216";
    /// The steps', around the ring from its top.
    pub const STEPS: [&str; 4] = ["#e1d473", "#8dd692", "#bda5f1", "#ef93bc"];
    const STEPS_LIGHT: [&str; 4] = ["#837600", "#398141", "#7453ae", "#b0457b"];
    /// Corners: a boxed control's, and a menu's, popover's or sheet's.
    pub const RADIUS_CONTROL: u32 = 4;
    pub const RADIUS_PANEL: u32 = 6;

    thread_local! {
        static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The window is drawn on the light sheet from now on, or not.
    pub fn set_light(light: bool) {
        LIGHT.set(light);
    }

    /// Whether the window is drawn on the light sheet.
    pub fn light() -> bool {
        LIGHT.get()
    }

    /// A colour as the sheet shown draws it.
    pub fn shown(hex: &str) -> &str {
        if light() { light_color(hex) } else { hex.trim() }
    }

    /// A colour of the dark sheet as the light sheet draws it.
    pub fn light_color(hex: &str) -> &str {
        match hex.trim() {
            TERMINAL_BG => "#ffffff",
            CANVAS => "#f5f7fa",
            SURFACE_ALT => "#edf1f7",
            SURFACE => "#ffffff",
            SELECTED_BG => "#e2eaf5",
            TITLEBAR_BG => "#e8eef5",
            SCRIM => "#0f172a52",
            PICKED => "#1d5fd6",
            LINE => "#d5dde9",
            LINE_HOVER => "#b8c5d9",
            TEXT => "#0f172a",
            MUTED => "#475569",
            DIM => "#64748b",
            BLUE_BORDER | BLUE => "#1d5fd6",
            TEAL => "#0d857e",
            TEAL_BG => "#e6f4f3",
            AMBER_BORDER => "#b37409",
            AMBER => "#9a6106",
            AMBER_BG => "#fdf5e6",
            ORANGE => "#c2590a",
            RED => "#c82829",
            RED_BG => "#fceaea",
            s if STEPS.contains(&s) => {
                STEPS_LIGHT[STEPS.iter().position(|c| *c == s).unwrap_or_default()]
            }
            "#388bfd55" => "#1d5fd633",
            // The hairline grid, Next before an answer, and a ready app's line.
            "#25355038" => "#0f172a0f",
            "#1f4882" | "#2e5483" => "#94b3ea",
            "#1f6f69" => "#9ed8d3",
            other => other,
        }
    }

    /// An SVG of the dark sheet as the light sheet draws it.
    pub fn theme_svg(svg: &str) -> String {
        let mut out = svg.to_string();
        for &(dark, light) in &[
            (TEXT, "#0f172a"),
            (MUTED, "#475569"),
            (DIM, "#64748b"),
            (BLUE_BORDER, "#1d5fd6"),
            (BLUE, "#1d5fd6"),
            (TEAL, "#0d857e"),
            (AMBER, "#9a6106"),
            (AMBER_BORDER, "#b37409"),
            (ORANGE, "#c2590a"),
            (RED, "#c82829"),
            (LINE, "#d5dde9"),
            (CANVAS, "#f5f7fa"),
            (SURFACE, "#ffffff"),
            (LINE_HOVER, "#b8c5d9"),
            (STEPS[0], STEPS_LIGHT[0]),
            (STEPS[1], STEPS_LIGHT[1]),
            (STEPS[2], STEPS_LIGHT[2]),
            (STEPS[3], STEPS_LIGHT[3]),
        ] {
            if out.contains(dark) {
                out = out.replace(dark, light);
            }
        }
        out
    }
}

/// Declarative GPUI element node.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub tag: &'static str,
    pub layer_name: Option<String>,
    pub id: Option<String>,
    pub role: Option<String>,
    pub aria_label: Option<String>,
    pub aria_selected: Option<bool>,
    pub placeholder: Option<String>,
    pub styles: Vec<(String, String)>,
    pub attrs: Vec<(String, String)>,
    pub text: Option<String>,
    pub action: Option<Action>,
    /// What a right click asks for, as a menu at the pointer.
    pub menu: Option<Action>,
    /// What a press anywhere in it does first, before what is pressed there.
    pub press_in: Option<Action>,
    /// A scroll: what scrolling up past its top asks for. Its children
    /// named by `id` keep their place when more goes in above them.
    pub at_top: Option<Action>,
    /// A scroll: the child it keeps in view, scrolled to whenever it changes.
    pub shows: Option<usize>,
    /// Drawn only while the scroll keyed so is away from its end.
    pub ends: Option<String>,
    /// A text field: which one.
    pub field: Option<Focus>,
    /// A tab that can be dragged.
    pub drag: Option<crate::panes_view::TabDrag>,
    /// Where a tab dropped here goes.
    pub drop: Option<crate::panes_view::DropTarget>,
    /// Shows that a tab dragged over it would drop here.
    pub drop_glow: bool,
    /// The agent whose message a file let go of here is added to.
    pub takes_files: Option<(PathBuf, u32)>,
    /// A picture of the person's, as a PNG.
    pub photo: Option<crate::added::Shown>,
    /// The button the keyboard is on.
    pub marked: bool,
    /// It acts as the pointer is let go where it was pressed, so its words
    /// can be dragged over.
    pub on_release: bool,
    /// Drawn only while the pointer is on the conversation's block it is in,
    /// or on the nearest box around it that `points`.
    pub on_point: bool,
    /// Drawn but while the pointer is there.
    pub off_point: bool,
    /// What is inside shows or hides while the pointer is on it.
    pub points: bool,
    /// Rich text: how each range of `text` is styled.
    pub runs: Vec<(std::ops::Range<usize>, Run)>,
    pub children: Vec<Element>,
}

/// How a range of rich text is styled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub strike: bool,
    pub underline: bool,
    pub color: Option<&'static str>,
    pub background: Option<&'static str>,
}

/// The key the window keeps a scroll's place under: its layer and its id.
pub fn scroll_key(layer: &str, id: &str) -> String {
    format!("layer:{layer}:{id}")
}

pub fn div() -> Element {
    Element {
        tag: "div",
        layer_name: None,
        id: None,
        role: None,
        aria_label: None,
        aria_selected: None,
        placeholder: None,
        styles: Vec::new(),
        attrs: Vec::new(),
        text: None,
        action: None,
        menu: None,
        press_in: None,
        at_top: None,
        shows: None,
        ends: None,
        field: None,
        drag: None,
        drop: None,
        drop_glow: false,
        takes_files: None,
        photo: None,
        marked: false,
        on_release: false,
        on_point: false,
        off_point: false,
        points: false,
        runs: Vec::new(),
        children: Vec::new(),
    }
}

/// Text whose ranges are styled apart, wrapping as one line of words.
pub fn rich(text: impl Into<String>, runs: Vec<(std::ops::Range<usize>, Run)>) -> Element {
    let mut el = div();
    el.tag = "rich";
    el.text = Some(text.into());
    el.runs = runs;
    el
}

/// A bar of `colour` along one side of its parent, over its own lines: a div
/// draws its border in one colour, so a selection's bar is a child of its own.
/// The parent is `position: relative`.
pub fn edge_bar(side: &str, width: u32, colour: &str) -> Element {
    let bar = div().style("position", "absolute").bg(colour);
    match side {
        "top" => bar.style("top", "0").style("left", "0").style("right", "0").h(width),
        _ => bar.style("top", "0").style("left", "0").style("bottom", "0").w(width),
    }
}

pub fn span(t: impl Into<String>) -> Element {
    let mut el = div();
    el.tag = "span";
    el.text = Some(t.into());
    el
}

/// One of Weft's own pictures (`asset`), at the width and height its styles give.
pub fn img_el(name: &str) -> Element {
    let mut el = div();
    el.tag = "img";
    el.attrs.push(("src".into(), name.into()));
    el
}

/// A small picture of the person's, at the width and height its styles give.
pub fn photo_el(photo: crate::added::Shown) -> Element {
    let mut el = div();
    el.tag = "img";
    el.photo = Some(photo);
    el
}

/// A picture drawn from SVG text made for it, such as a progress ring.
pub fn svg_el(svg: String) -> Element {
    let mut el = div();
    el.tag = "img";
    el.attrs.push(("svg".into(), svg));
    el
}

/// The bytes of one of Weft's own pictures, an SVG: its banner, the woven mark
/// and its name, drawn for a dark background.
pub fn asset(name: &str) -> Option<&'static [u8]> {
    match name {
        "weft-banner" => Some(include_bytes!("../../../assets/weft-banner-dark.svg")),
        "weft-banner-light" => Some(include_bytes!("../../../assets/weft-banner-light.svg")),
        // A short arc that sweeps round a running Eval's ring.
        "weft-sweep" => Some(include_bytes!("../../../assets/weft-sweep.svg")),
        _ => None,
    }
}

/// One of the desktop's text fields: a line, or an area that grows with its lines.
pub fn input_el(field: Focus) -> Element {
    let mut el = div();
    el.tag = "input";
    el.field = Some(field);
    el
}

pub fn textarea_el(field: Focus) -> Element {
    let mut el = div();
    el.tag = "textarea";
    el.field = Some(field);
    el
}

/// A pane's terminal, which the window paints from its own cells.
pub fn terminal_el(project: &Path, pane: u32) -> Element {
    let mut el = div();
    el.tag = "terminal";
    el.attrs.push(("data-project".into(), project.to_string_lossy().into_owned()));
    el.attrs.push(("data-pane".into(), pane.to_string()));
    el
}

/// The file open in a pane, whose page the window places here; `covered`
/// while something is drawn over it.
pub fn viewer_el(id: u64, covered: bool) -> Element {
    let mut el = div();
    el.tag = "viewer";
    el.attrs.push(("data-id".into(), id.to_string()));
    if covered {
        el.attrs.push(("data-covered".into(), "true".into()));
    }
    el
}

/// The divider between a conversation and its file, which the person drags;
/// `width` is the conversation's.
pub fn divider_el(width: f32) -> Element {
    let mut el = div();
    el.tag = "divider";
    el.attrs.push(("data-width".into(), format!("{width:.0}")));
    el
}

/// A slider: pressed or dragged along, it shows the level under the pointer
/// and does what that level's `level_el` does as it is let go.
pub fn slider_el() -> Element {
    let mut el = div();
    el.tag = "slider";
    el
}

/// One level of a slider, in order, for the keyboard to be on. The pointer's
/// is the slider's own.
pub fn level_el(action: impl Into<Action>) -> Element {
    let mut el = div().on_click(action);
    el.tag = "level";
    el
}

impl Element {
    /// A sign: named for a screen reader and, being a button or nothing
    /// else, says that name under the pointer.
    pub fn is_sign(&self) -> bool {
        self.aria_label.is_some() && self.role.as_deref().is_none_or(|r| r == "button")
    }

    /// What a screen reader calls it: its name, or for something to press
    /// without one, the words on it, less those of what is pressed inside it.
    pub fn said(&self) -> Option<String> {
        let words = || {
            let mut out = String::new();
            self.collect_text(&mut out, &|e: &Element| e.action.is_none());
            Some(out).filter(|t| !t.trim().is_empty())
        };
        self.aria_label.clone().or_else(|| self.action.as_ref().and_then(|_| words()))
    }

    /// Whether something inside it is pressed on its own, as a row's menu is.
    /// A screen reader takes a button for one thing, with nothing in it.
    pub fn holds_presses(&self) -> bool {
        self.children.iter().any(|c| c.action.is_some() || c.holds_presses())
    }

    pub fn layer(mut self, name: impl Into<String>) -> Self {
        self.layer_name = Some(name.into());
        self
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn aria_selected(mut self, selected: bool) -> Self {
        self.aria_selected = Some(selected);
        self
    }

    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.placeholder = Some(p.into());
        self
    }

    pub fn attr(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.attrs.push((k.into(), v.into()));
        self
    }

    pub fn style(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        let k = k.into();
        let v = v.into();
        if let Some(existing) = self.styles.iter_mut().find(|(ek, _)| *ek == k) {
            existing.1 = v;
        } else {
            self.styles.push((k, v));
        }
        self
    }

    pub fn flex_row(self) -> Self {
        self.style("display", "flex").style("flex-direction", "row")
    }

    pub fn flex_col(self) -> Self {
        self.style("display", "flex").style("flex-direction", "column")
    }

    pub fn items_center(self) -> Self {
        self.style("align-items", "center")
    }

    pub fn items_start(self) -> Self {
        self.style("align-items", "flex-start")
    }

    pub fn items_end(self) -> Self {
        self.style("align-items", "flex-end")
    }

    pub fn items_baseline(self) -> Self {
        self.style("align-items", "baseline")
    }

    pub fn justify_between(self) -> Self {
        self.style("justify-content", "space-between")
    }

    pub fn justify_center(self) -> Self {
        self.style("justify-content", "center")
    }

    pub fn justify_end(self) -> Self {
        self.style("justify-content", "flex-end")
    }

    pub fn self_stretch(self) -> Self {
        self.style("align-self", "stretch")
    }

    pub fn flex_1(self) -> Self {
        self.style("flex", "1 1 0").style("min-width", "0").style("min-height", "0")
    }

    pub fn shrink_0(self) -> Self {
        self.style("flex-shrink", "0")
    }

    pub fn gap(self, px: u32) -> Self {
        self.style("gap", format!("{px}px"))
    }

    pub fn w(self, px: u32) -> Self {
        self.style("width", format!("{px}px"))
    }

    pub fn h(self, px: u32) -> Self {
        self.style("height", format!("{px}px"))
    }

    pub fn pad(self, v: u32, h: u32) -> Self {
        self.style("padding", format!("{v}px {h}px"))
    }

    pub fn bg(self, color: &str) -> Self {
        self.style("background", color)
    }

    pub fn color(self, color: &str) -> Self {
        self.style("color", color)
    }

    pub fn font_size(self, px: u32) -> Self {
        self.style("font-size", format!("{px}px"))
    }

    pub fn font_weight(self, w: u32) -> Self {
        self.style("font-weight", w.to_string())
    }

    pub fn font_mono(self) -> Self {
        self.style("font-family", "'JetBrains Mono'")
    }

    /// A box around the element: a control, so with the control's corners.
    pub fn border(self, color: &str) -> Self {
        self.style("border", format!("1px solid {color}"))
            .style("border-radius", format!("{}px", palette::RADIUS_CONTROL))
    }

    /// A dashed box with a control's corners: a chip that shows or hides
    /// others, not a thing of its own.
    pub fn border_dashed(self, color: &str) -> Self {
        self.style("border", format!("1px dashed {color}"))
            .style("border-radius", format!("{}px", palette::RADIUS_CONTROL))
    }

    /// A panel's corners: a menu, a popover or a sheet over the page.
    pub fn panel_corners(self) -> Self {
        self.style("border-radius", format!("{}px", palette::RADIUS_PANEL))
    }

    pub fn border_bottom(self, color: &str) -> Self {
        self.style("border-bottom", format!("1px solid {color}"))
    }

    pub fn border_top(self, color: &str) -> Self {
        self.style("border-top", format!("1px solid {color}"))
    }

    pub fn border_right(self, color: &str) -> Self {
        self.style("border-right", format!("1px solid {color}"))
    }

    pub fn border_left(self, color: &str) -> Self {
        self.style("border-left", format!("1px solid {color}"))
    }

    pub fn text(mut self, t: impl Into<String>) -> Self {
        self.text = Some(t.into());
        self
    }

    pub fn drag(mut self, tab: crate::panes_view::TabDrag) -> Self {
        self.drag = Some(tab);
        self
    }

    pub fn drop_on(mut self, target: crate::panes_view::DropTarget) -> Self {
        self.drop = Some(target);
        self
    }

    pub fn takes_files(mut self, project: &Path, pane: u32) -> Self {
        self.takes_files = Some((project.to_path_buf(), pane));
        self
    }

    pub fn drop_glow(mut self) -> Self {
        self.drop_glow = true;
        self
    }

    pub fn on_click(mut self, action: impl Into<Action>) -> Self {
        self.action = Some(action.into());
        self
    }

    /// A press anywhere in it does this first, then what is pressed does its own.
    pub fn on_press_in(mut self, action: impl Into<Action>) -> Self {
        self.press_in = Some(action.into());
        self
    }

    /// A click on words that can be picked: done as the pointer is let go, if
    /// it picked nothing.
    pub fn on_release(mut self, action: impl Into<Action>) -> Self {
        self.on_release = true;
        self.on_click(action)
    }

    /// Drawn only while the pointer is on the conversation's block it is in,
    /// or on the nearest box around it that `points`.
    pub fn on_point(mut self) -> Self {
        self.on_point = true;
        self
    }

    /// Drawn but while the pointer is there.
    pub fn off_point(mut self) -> Self {
        self.off_point = true;
        self
    }

    /// What is inside shows or hides while the pointer is on it.
    pub fn points(mut self) -> Self {
        self.points = true;
        self
    }

    /// Whether its children stand on one line.
    pub fn is_row(&self) -> bool {
        match self.styles.iter().find(|(k, _)| k == "flex-direction") {
            Some((_, way)) => way == "row",
            None => self.children.iter().any(|c| c.tag == "span"),
        }
    }

    /// A right click: its menu, at the pointer.
    pub fn on_right_click(mut self, action: impl Into<Action>) -> Self {
        self.menu = Some(action.into());
        self
    }

    /// Drawn only while the scroll with this layer and id is away from its end.
    pub fn ends(mut self, layer: &str, id: &str) -> Self {
        self.ends = Some(scroll_key(layer, id));
        self
    }

    pub fn at_top(mut self, action: impl Into<Action>) -> Self {
        self.at_top = Some(action.into());
        self
    }

    /// A scroll that keeps its child `at` in view.
    pub fn shows(mut self, at: usize) -> Self {
        self.shows = Some(at);
        self
    }

    pub fn child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, iter: impl IntoIterator<Item = Element>) -> Self {
        self.children.extend(iter);
        self
    }

    /// Find the first descendant or self matching `layer-name`.
    pub fn find_layer(&self, name: &str) -> Option<&Element> {
        if self.layer_name.as_deref() == Some(name) {
            return Some(self);
        }
        for c in &self.children {
            if let Some(found) = c.find_layer(name) {
                return Some(found);
            }
        }
        None
    }

    /// Find the first descendant or self with `on_click` action `act`.
    pub fn find_action(&self, act: &Action) -> Option<&Element> {
        if self.action.as_ref() == Some(act) {
            return Some(self);
        }
        for c in &self.children {
            if let Some(found) = c.find_action(act) {
                return Some(found);
            }
        }
        None
    }

    /// Collect all visible text in pre-order traversal.
    pub fn all_text(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out, &|_| true);
        out
    }

    fn collect_text(&self, out: &mut String, reads: &dyn Fn(&Element) -> bool) {
        if let Some(t) = &self.text {
            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(t);
        }
        for c in self.children.iter().filter(|c| reads(c)) {
            c.collect_text(out, reads);
        }
    }
}

#[cfg(test)]
mod tests {
    /// The banner is in the program, so the header draws it wherever the
    /// app was installed and whatever folder it was started from.
    /// A sign, a button that shows a picture, says its name under the
    /// pointer; a group named for a screen reader, whose words are shown
    /// beside it, does not.
    #[test]
    fn only_a_sign_says_its_name_under_the_pointer() {
        use crate::gpui::div;
        let resume = || div().role("button").child(div().text("Resume"));
        let press = || crate::action::WindowAct::ClosePopovers;
        assert_eq!(resume().on_click(press()).said().as_deref(), Some("Resume"));
        assert_eq!(resume().said(), None, "nothing to press");
        let named = resume().aria_label("Resume claude").on_click(press());
        assert_eq!(named.said().as_deref(), Some("Resume claude"));
        assert!(div().role("button").aria_label("Menu").is_sign());
        assert!(div().aria_label("Weft").is_sign());
        assert!(!div().role("radiogroup").aria_label("Appearance").is_sign());
        assert!(!div().role("button").is_sign(), "no name");
    }

    /// A row that is pressed and has a button in it: each is reached.
    #[test]
    fn a_row_says_its_own_words_and_that_it_holds_a_button() {
        use crate::gpui::div;
        let press = || crate::action::WindowAct::ClosePopovers;
        let plus = div().aria_label("Start an agent").text("+").on_click(press());
        let row = div().on_click(press()).child(div().text("weft")).child(div().child(plus));
        assert_eq!(row.said().as_deref(), Some("weft"));
        assert!(row.holds_presses());
        assert!(!div().on_click(press()).child(div().text("weft")).holds_presses());
    }

    #[test]
    fn the_banner_is_in_the_program() {
        let banner = super::asset("weft-banner").expect("the banner");
        assert!(banner.starts_with(b"<svg"), "an SVG");
    }

    use super::palette::*;

    /// The value `tokens.css` gives a custom property.
    fn token(name: &str) -> String {
        let css = include_str!("../tokens.css");
        let at =
            css.find(&format!("{name}:")).unwrap_or_else(|| panic!("{name} not in tokens.css"));
        let value = &css[at + name.len() + 1..];
        value[..value.find(';').unwrap()].trim().to_string()
    }

    #[test]
    fn the_palette_is_the_guideline_tokens() {
        for (ours, name) in [
            (CANVAS, "--fab7-canvas"),
            (SURFACE, "--fab7-surface"),
            (SURFACE_ALT, "--fab7-panel"),
            (TERMINAL_BG, "--fab7-void"),
            (SELECTED_BG, "--fab7-selected"),
            (TITLEBAR_BG, "--fab7-titlebar"),
            (LINE, "--fab7-line"),
            (LINE_HOVER, "--fab7-line-hover"),
            (TEXT, "--fab7-text"),
            (MUTED, "--fab7-muted"),
            (DIM, "--fab7-faint"),
            (AMBER, "--fab7-amber-text"),
            (AMBER_BORDER, "--fab7-amber"),
            (AMBER_BG, "--fab7-amber-bg"),
            (TEAL, "--fab7-teal"),
            (TEAL_BG, "--fab7-teal-bg"),
            (BLUE, "--fab7-button"),
            (BLUE_BORDER, "--fab7-accent"),
            (RED, "--fab7-danger"),
            (RED_BG, "--fab7-danger-bg"),
        ] {
            assert_eq!(ours, token(name), "{name}");
        }
        assert_eq!(format!("{RADIUS_CONTROL}px"), token("--weft-radius-control"));
        assert_eq!(format!("{RADIUS_PANEL}px"), token("--weft-radius-panel"));
    }
}
