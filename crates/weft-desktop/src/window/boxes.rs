//! One element of the tree as a GPUI box: its text, its styles, what it
//! holds and what it hears.

use super::*;

/// The text an element's own words and children are drawn in: its parent's,
/// with what its styles change.
fn text_of(el: &Element, parent: InheritedText) -> InheritedText {
    let mut text = parent;
    for (k, v) in &el.styles {
        match k.as_str() {
            "color" => text.color = parse_color(v),
            "font-size" => {
                if let Some(n) = parse_px(v) {
                    text.font_size = n;
                }
            }
            "font-weight" => {
                if let Ok(w) = v.parse::<f32>() {
                    text.font_weight = FontWeight(w);
                }
            }
            "font-family" => text.font_mono = v.contains("Mono"),
            "line-height" => {
                if let Some(n) = parse_px(v) {
                    text.line_height = Some(n);
                }
            }
            "white-space" => {
                text.nowrap = v == "nowrap";
                text.pre = v == "pre" || v == "pre-wrap";
            }
            "text-overflow" => text.ellipsis = v == "ellipsis",
            _ => {}
        }
    }
    text.clicked |= el.action.is_some();
    text
}

/// An attribute's or a style's value, by its name.
fn value_of<'a>(named: &'a [(String, String)], name: &str) -> Option<&'a str> {
    named.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// A box stretched across its parent, where it has no size of its own there.
pub(super) fn stretched(d: Div, el: &Element, parent_is_row: bool) -> Div {
    if value_of(&el.styles, "align-self") != Some("stretch") {
        return d;
    }
    let has = |k: &str| value_of(&el.styles, k).is_some();
    match parent_is_row {
        true if !has("height") => d.h_full(),
        false if !has("width") => d.w_full(),
        _ => d,
    }
}

/// A box in its element's styles, and whether it lays its children in a row.
fn styled(d: Div, el: &Element, parent_is_row: bool) -> (Div, bool) {
    let mut d = d;
    let mut child_is_row = false;
    // If an element contains inline `span` children and has no explicit flex-direction,
    // lay them out horizontally like HTML inline spans.
    if el.children.iter().any(|c| c.tag == "span")
        && value_of(&el.styles, "flex-direction").is_none()
    {
        d = d.flex().flex_row().items_center();
        child_is_row = true;
    }
    for (k, v) in &el.styles {
        if k == "flex-direction" {
            child_is_row = v == "row";
        }
        // One the window does not draw is left out; a test keeps the views to those it does.
        d = style(d, k, v).unwrap_or_else(|d| d);
    }
    (stretched(d, el, parent_is_row), child_is_row)
}

/// The room a box gives its children, itself with a width and a height from
/// around it or not.
fn room_inside(el: &Element, (width, height): (bool, bool)) -> Room {
    let flex =
        el.styles.iter().any(|(k, v)| (k == "display" && v == "flex") || k == "flex-direction")
            || el.children.iter().any(|c| c.tag == "span");
    let column = el.styles.iter().any(|(k, v)| k == "flex-direction" && v == "column");
    Room { width, height, flex, row: flex && !column }
}

/// How a range of rich text is drawn, but for its font.
fn highlight(run: &crate::gpui::Run) -> ::gpui::HighlightStyle {
    ::gpui::HighlightStyle {
        color: run.color.map(|c| parse_color(c).into()),
        background_color: run.background.map(|c| parse_color(c).into()),
        font_weight: run.bold.then_some(FontWeight::SEMIBOLD),
        font_style: run.italic.then_some(::gpui::FontStyle::Italic),
        underline: run
            .underline
            .then(|| ::gpui::UnderlineStyle { thickness: px(1.), ..Default::default() }),
        strikethrough: run
            .strike
            .then(|| ::gpui::StrikethroughStyle { thickness: px(1.), ..Default::default() }),
        ..Default::default()
    }
}

/// The project and pane of an element that shows a terminal.
fn terminal_of(el: &Element) -> Option<(PathBuf, u32)> {
    let project = value_of(&el.attrs, "data-project")?;
    let pane = value_of(&el.attrs, "data-pane")?.parse().ok()?;
    Some((PathBuf::from(project), pane))
}

/// The key a conversation's list is kept under.
fn list_key(el: &Element, path: &str) -> String {
    match (&el.layer_name, &el.id) {
        (Some(ln), Some(id)) => crate::gpui::scroll_key(ln, id),
        _ => format!("node:{path}"),
    }
}

/// A box that moves by itself while it shows, as its `animation` says; any
/// other as it is.
fn moving(d: Div, el: &Element, path: &str) -> AnyElement {
    let animated = |way: &str| el.styles.iter().any(|(k, v)| k == "animation" && v == way);
    // Under way: it breathes, so a running Eval moves while it runs.
    if animated("pulse") {
        let pulse = Animation::new(Duration::from_millis(1600))
            .repeat()
            .with_easing(::gpui::pulsating_between(0.35, 1.0));
        let id = ElementId::Name(SharedString::from(format!("pulse:{path}")));
        return d.with_animation(id, pulse, |d, t| d.opacity(t)).into_any_element();
    }
    // A bar of the wave, while the person speaks.
    if let Some(from) = el.styles.iter().find_map(|(k, v)| match k.as_str() {
        "animation" => v.strip_prefix("wave ")?.parse::<f32>().ok(),
        _ => None,
    }) {
        let rise = Animation::new(Duration::from_millis(2 * WAVE_MS)).repeat();
        let id = ElementId::Name(SharedString::from(format!("wave:{path}")));
        let from = from * 10.0 / WAVE_MS as f32;
        return d
            .with_animation(id, rise, move |d, t| d.h(px(24.0 * wave(t * 2.0 + from))))
            .into_any_element();
    }
    // Still working: its stripe runs along the bar, again and again.
    if animated("slide") {
        let slide =
            Animation::new(Duration::from_millis(1800)).repeat().with_easing(::gpui::ease_in_out);
        let id = ElementId::Name(SharedString::from(format!("slide:{path}")));
        return d
            .with_animation(id, slide, |d, t| d.left(::gpui::relative(t * 1.3 - 0.3)))
            .into_any_element();
    }
    d.into_any_element()
}

/// The hover group of a box that `points`.
const POINTED: &str = "pointed";

impl GpuiDesktopView {
    /// One element as a box, with all it holds. `room` is the box it sits in,
    /// while its parts are still to be found.
    pub(super) fn build_gpui_box(
        &self,
        el: &Element,
        parent_text: InheritedText,
        parent_is_row: bool,
        path: &str,
        room: Option<Room>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.hides_at_end(el) {
            return gpui_div().into_any_element();
        }
        // The size this box gets from around it, when it gets one.
        let own = room.map(|r| sized(el, parent_is_row, r));
        // A box that reads nothing as it is drawn is a part: laid out again
        // only when it changes. A box holding a terminal, a field or a page is
        // built here each time, and its other boxes become parts.
        if own == Some((true, true))
            && el.field.is_none()
            && !el.children.is_empty()
            && !holds_terminal(el)
            && !reads_as_drawn(el)
        {
            return self.part(el, parent_text, parent_is_row, path, cx);
        }
        if el.tag == "img" {
            if el.styles.iter().any(|(k, v)| k == "animation" && v == "spin") {
                return spinning(el, path);
            }
            return picture(el);
        }
        let text = text_of(el, parent_text);
        let (mut d, child_is_row) = styled(self.blank(el, text), el, parent_is_row);

        if let Some(which) = el.field {
            return self.text_field(el, which, d, text, path, cx);
        }
        match el.tag {
            // The file open in a pane, its page laid over this box.
            #[cfg(target_os = "macos")]
            "viewer" => {
                if let Some(view) = self.page(el, cx) {
                    return d.child(view).into_any_element();
                }
            }
            "slider" => d = d.child(Self::slides(el, cx)),
            "divider" => return Self::divider(d, el, cx),
            // A pane's terminal, painted from its own cells.
            "terminal" => {
                if let Some((project, pane)) = terminal_of(el) {
                    let view = self.terminal_view(&project, pane, cx);
                    return self
                        .terminal_pointer(d.size_full(), project, pane, cx)
                        .child(view)
                        .into_any_element();
                }
            }
            _ => {}
        }
        d = self.with_words(d, el, text, path);

        // A conversation: a list that lays out only the blocks in sight.
        if let Some(older) = el.at_top.clone() {
            let key = list_key(el, path);
            let gap = value_of(&el.styles, "gap")
                .and_then(|v| v.trim_end_matches("px").parse().ok())
                .unwrap_or(0.0);
            let shown = self.listed(el, &key, text, path, older, gap, cx);
            return self.conversation_pointer(d, key, cx).child(shown).into_any_element();
        }

        let inner = own.map(|own| room_inside(el, own));
        for (idx, child) in el.children.iter().enumerate() {
            let child_path = format!("{path}/{idx}");
            d = d.child(self.build_gpui_element(child, text, child_is_row, &child_path, inner, cx));
        }
        d = Self::hears_presses(Self::takes_drops(d, el, cx), el, cx);

        // The button the keyboard is on: a ring around it, its place as it was.
        if el.marked {
            let blue = parse_color(palette::BLUE_BORDER).into();
            let ring = BoxShadow::new(px(0.), px(0.), blue).spread_radius(px(2.)).inset();
            d = d.shadow(vec![ring]);
        }
        let (scroll_x, scroll_y) = scroll_axes(&el.styles);
        if scroll_x
            || scroll_y
            || el.action.is_some()
            || el.menu.is_some()
            || el.drag.is_some()
            || value_of(&el.attrs, "title").is_some()
            || el.aria_label.is_some()
        {
            return self.stateful(d, el, path, cx);
        }
        moving(d, el, path)
    }

    /// Whether an element that shows only while its scroll is away from its
    /// end is hidden now; what it was drawn for is kept.
    fn hides_at_end(&self, el: &Element) -> bool {
        let Some(key) = &el.ends else { return false };
        let end = self.at_its_end(key);
        self.drawn_at_end.borrow_mut().insert(key.clone(), end);
        end
    }

    /// The block of a conversation being built, by its hover group.
    fn block_row(&self) -> Option<SharedString> {
        self.picks.saying.borrow().as_ref().map(|s| s.row.clone())
    }

    /// A box with nothing in it yet, in its text's style.
    fn blank(&self, el: &Element, text: InheritedText) -> Div {
        let mut d: Div = gpui_div()
            .text_color(text.color)
            .text_size(px(text.font_size))
            .font_weight(text.font_weight);
        // A test finds an element's bounds by its layer's name.
        if let Some(name) = &el.layer_name {
            d = d.debug_selector(|| name.clone());
        }
        let row = self.block_row();
        if row.is_some() && el.text.is_some() && !text.clicked {
            d = d.cursor_text();
        }
        // A sign on a message, under the pointer; none while words are picked.
        if el.on_point {
            d = d.opacity(0.0);
            let of = row.unwrap_or(SharedString::from(POINTED));
            if self.picks.picking.is_none() {
                d = d.group_hover(of, |s| s.opacity(1.0));
            }
        }
        if el.off_point {
            d = d.group_hover(POINTED, |s| s.opacity(0.0));
        }
        if el.points {
            d = d.group(POINTED);
        }
        if text.font_mono {
            d = d.font_family(crate::fonts::MONO);
        }
        let line =
            text.line_height.unwrap_or_else(|| crate::fonts::line(text.font_size, text.font_mono));
        d = d.line_height(px(line));
        if text.nowrap {
            d = d.whitespace_nowrap();
        }
        if text.ellipsis {
            d = d.overflow_x_hidden().text_ellipsis();
        }
        d
    }

    /// The page of the file an element shows, when the window has it.
    #[cfg(target_os = "macos")]
    fn page(
        &self,
        el: &Element,
        cx: &mut Context<Self>,
    ) -> Option<::gpui::Entity<crate::viewer::ViewerView>> {
        let id = value_of(&el.attrs, "data-id")?.parse().ok()?;
        self.viewer_view(id, value_of(&el.attrs, "data-covered").is_some(), cx)
    }

    /// The divider beside a file: dragged, the conversation's width follows.
    fn divider(d: Div, el: &Element, cx: &mut Context<Self>) -> AnyElement {
        let width: f32 = value_of(&el.attrs, "data-width")
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::files::CONVERSATION_WIDTH);
        d.cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _window, cx| {
                    this.resizing = Some((f32::from(e.position.x), width));
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// A box with its element's own words in it, if it has any.
    fn with_words(&self, d: Div, el: &Element, text: InheritedText, path: &str) -> Div {
        let Some(t) = &el.text else { return d };
        // Rich text: one run of words, each range in its own style.
        if el.tag == "rich" {
            let highlights: Vec<(Range<usize>, ::gpui::HighlightStyle)> =
                el.runs.iter().map(|(range, run)| (range.clone(), highlight(run))).collect();
            let mono: Vec<(Range<usize>, SharedString)> = el
                .runs
                .iter()
                .filter(|(_, run)| run.mono)
                .map(|(range, _)| (range.clone(), SharedString::from(crate::fonts::MONO)))
                .collect();
            return d.child(self.picks.words(t, t, 0, path, highlights).mono(mono));
        }
        if t.is_empty() {
            return d;
        }
        let Some(lines) = text_lines(t, text.pre, text.nowrap) else {
            return d.child(self.picks.words(t, t, 0, path, Vec::new()));
        };
        let lh = text.line_height.unwrap_or(text.font_size * 1.4);
        let mut lines_col = gpui_div().flex().flex_col().w_full();
        let mut from = 0;
        for (line, nowrap) in lines {
            let row = gpui_div().min_h(px(lh));
            let row = if nowrap { row.whitespace_nowrap() } else { row };
            let words = self.picks.words(line, t, from, path, Vec::new());
            lines_col = lines_col.child(row.child(words));
            from += line.len() + 1;
        }
        d.child(lines_col)
    }

    /// A box that takes a tab or files let go over it, where its element does.
    fn takes_drops(mut d: Div, el: &Element, cx: &mut Context<Self>) -> Div {
        // A tab dragged over: shown where it would go, and taken there.
        if el.drop_glow {
            d = d.drag_over::<TabDrag>(|s, _, _, _| {
                s.bg(parse_color(palette::SELECTED_BG))
                    .border_2()
                    .border_dashed()
                    .border_color(parse_color(palette::BLUE_BORDER))
            });
        }
        if let Some(target) = el.drop {
            d = d.on_drop(cx.listener(move |this, dragged: &TabDrag, window, cx| {
                let act = PaneAct::DropTab { group: dragged.group, tab: dragged.tab, target };
                this.dispatch_action(act.into(), window, cx);
            }));
        }
        if let Some((project, pane)) = el.takes_files.clone() {
            d = d.on_drop(cx.listener(move |this, dropped: &ExternalPaths, _, cx| {
                let given = dropped.paths().iter().cloned().map(Given::File).collect();
                this.give(&project, pane, given, cx);
            }));
        }
        d
    }

    /// A box that hears a press anywhere in it, before what is pressed there.
    fn hears_presses(d: Div, el: &Element, cx: &mut Context<Self>) -> Div {
        let Some(action) = el.press_in.clone() else { return d };
        d.capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            if e.button == MouseButton::Left {
                this.dispatch_action(action.clone(), window, cx);
            }
        }))
    }

    /// A box the window keeps something of from frame to frame: a scroll, a
    /// button, a dragged tab or a sign.
    fn stateful(&self, d: Div, el: &Element, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let (scroll_x, scroll_y) = scroll_axes(&el.styles);
        // A scroll with an id keeps its place under that id, not its
        // place on screen: one pane shows many agents in turn.
        let id_str = match (&el.layer_name, el.id.as_ref().filter(|_| scroll_x || scroll_y)) {
            (Some(ln), Some(id)) => crate::gpui::scroll_key(ln, id),
            (Some(ln), None) => format!("layer:{ln}:{path}"),
            (None, Some(id)) => format!("id:{id}"),
            (None, None) => format!("node:{path}"),
        };
        let mut stateful = d.id(ElementId::Name(SharedString::from(id_str.clone())));
        if scroll_x {
            stateful = stateful.overflow_x_scroll();
        }
        if scroll_y {
            stateful = stateful.overflow_y_scroll();
        }
        if let Some(at) = el.shows {
            let called = el.children.get(at).and_then(|c| c.layer_name.as_deref());
            let (handle, moved) = self.shown_scroll(&id_str, at, called);
            if moved && handle.bounds().size.width == px(0.0) {
                Self::draw_again(path, cx);
            }
            stateful = stateful.track_scroll(&handle);
        }
        if let Some(tab) = el.drag.clone() {
            stateful = stateful.on_drag(tab, |tab, _, _, cx| cx.new(|_| DragChip(tab.clone())));
        }
        // A sign's name, for a screen reader and under the pointer.
        let sign = el.aria_label.clone().filter(|_| el.is_sign());
        if let Some(name) = sign.or_else(|| value_of(&el.attrs, "title").map(String::from)) {
            let said = SharedString::from(name);
            stateful = stateful.tooltip(move |_, cx| cx.new(|_| SignName(said.clone())).into());
        }
        if self.read_aloud.get() {
            stateful = Self::read_as(stateful, el, cx);
        }
        self.pressable(stateful, el, cx).into_any_element()
    }

    /// What a screen reader is told of a box, and its press.
    fn read_as(
        mut d: ::gpui::Stateful<Div>,
        el: &Element,
        cx: &mut Context<Self>,
    ) -> ::gpui::Stateful<Div> {
        let Some(said) = el.said() else { return d };
        let role = match el.role.as_deref() {
            Some("menu") => Role::Group,
            Some("radio") => Role::RadioButton,
            Some("radiogroup") => Role::RadioGroup,
            Some("switch") => Role::Switch,
            Some("tab") => Role::Tab,
            Some("tablist") => Role::TabList,
            Some("textbox") => Role::TextInput,
            None if el.action.is_none() => Role::Image,
            _ if el.holds_presses() => Role::Group,
            _ => Role::Button,
        };
        d = d.aria_label(said).role(role);
        if let Some(on) = el.aria_selected {
            d = match role {
                // Some select it, and some press it.
                Role::RadioButton => d.aria_toggled(on.into()).aria_selected(on),
                Role::Switch => d.aria_toggled(on.into()),
                _ => d.aria_selected(on),
            };
        }
        if let Some(action) = el.action.clone() {
            let press = cx.listener(move |this, _: &(), window, cx| {
                this.click(action.clone(), window, cx);
            });
            d = d.on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                press(&(), window, cx);
            });
        }
        d
    }

    /// What a box does when it is clicked, and the menu a right click opens.
    fn pressable(
        &self,
        mut d: ::gpui::Stateful<Div>,
        el: &Element,
        cx: &mut Context<Self>,
    ) -> ::gpui::Stateful<Div> {
        // A slider's levels are for the keyboard: it has the pointer itself.
        if let Some(action) = el.action.clone().filter(|_| el.tag != "level") {
            let in_block = self.block_row().is_some();
            d = d.cursor_pointer();
            if !(self.picks.picking.is_some() && in_block) {
                d = d.hover(|s| s.opacity(0.88));
            }
            let on_release = el.on_release && in_block;
            d = d.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if on_release {
                        this.picks.pressed = Some(action.clone());
                        return;
                    }
                    cx.stop_propagation();
                    this.click(action.clone(), window, cx);
                }),
            );
        }
        if let Some(action) = el.menu.clone() {
            d = d.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if let Ok(mut guard) = this.shared.lock() {
                        guard.app.pointer = (f32::from(e.position.x), f32::from(e.position.y));
                    }
                    this.dispatch_action(action.clone(), window, cx);
                }),
            );
        }
        d
    }
}
