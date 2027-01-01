//! A text field: its words, and the pointer on them.

use super::*;

impl GpuiDesktopView {
    /// A text field: its words drawn by the field element, the pointer
    /// placing the caret and dragging a selection.
    pub(super) fn text_field(
        &self,
        el: &Element,
        which: Focus,
        d: Div,
        text_style: InheritedText,
        path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(element) = self.field_words(el, which, text_style, cx) else {
            return d.into_any_element();
        };
        let d = d.flex().flex_row().items_center().gap(px(8.)).cursor_text();
        let mut field_box = Self::field_pointer(d, which, cx).child(element);
        // What sits inside the field beside its words.
        for (idx, child) in el.children.iter().enumerate() {
            let child_path = format!("{path}/{idx}");
            field_box = field_box.child(self.build_gpui_element(
                child,
                text_style,
                true,
                &child_path,
                None,
                cx,
            ));
        }
        field_box.into_any_element()
    }

    /// A field's words as they are drawn now. `None` when the field is not
    /// there.
    fn field_words(
        &self,
        el: &Element,
        which: Focus,
        text_style: InheritedText,
        cx: &mut Context<Self>,
    ) -> Option<FieldElement<Self>> {
        let snapshot = self.shared.lock().ok().and_then(|mut g| {
            let is_focused = g.app.typing.focus == which;
            let open = g.app.open_words().filter(|_| which == Focus::Message);
            field(&mut g.app, which).map(|f| {
                let text = f.text().to_string();
                let all = (f.selection(), f.cursor(), f.marked.clone(), f.shape());
                (is_focused, open, text, all)
            })
        });
        let (is_focused, open, text, all) = snapshot?;
        let (selection, cursor, marked, shape) = all;
        // Only the focused field's paint is kept for the pointer and the input method.
        let painted = if is_focused { Rc::clone(&self.painted) } else { Rc::default() };
        Some(FieldElement {
            view: cx.entity(),
            focus: self.focus_handle.clone(),
            focused: is_focused,
            text,
            selection,
            cursor,
            marked,
            open,
            placeholder: el.placeholder.clone().unwrap_or_default(),
            shape,
            look: field_look(el, which, text_style),
            painted,
        })
    }

    /// The pointer on a field: a press places the caret, a drag selects.
    fn field_pointer(d: Div, which: Focus, cx: &mut Context<Self>) -> Div {
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.focus_handle.focus(window, cx);
                let Ok(mut guard) = this.shared.lock() else { return };
                // What is spoken into it is not typed over.
                if which == Focus::Message && guard.app.speaks_here() {
                    return;
                }
                let was = guard.app.typing.focus == which;
                guard.app.typing.focus = which;
                let at = if was { this.painted.borrow().index_for(e.position) } else { None };
                if let Some(f) = field(&mut guard.app, which)
                    && let Some(at) = at
                {
                    if e.modifiers.shift { f.select_to(at) } else { f.select(at..at) }
                }
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _window, cx| {
            if e.pressed_button != Some(MouseButton::Left) {
                return;
            }
            let Ok(mut guard) = this.shared.lock() else { return };
            if guard.app.typing.focus != which {
                return;
            }
            let Some(at) = this.painted.borrow().index_for(e.position) else { return };
            if let Some(f) = field(&mut guard.app, which) {
                f.select_to(at);
            }
            cx.notify();
        }))
    }
}

/// A field's colours, its line's height and how many lines it grows to.
fn field_look(el: &Element, which: Focus, text_style: InheritedText) -> Look {
    Look {
        line_height: text_style.line_height.unwrap_or(text_style.font_size * 1.4),
        color: parse_color(palette::TEXT),
        placeholder: parse_color(palette::DIM),
        open: parse_color(palette::MUTED),
        caret: parse_color(palette::TEXT),
        selection: parse_color("#388bfd55"),
        max_lines: if el.tag == "input"
            && matches!(which, Focus::Search | Focus::Setting | Focus::SealWords)
        {
            1
        } else {
            6
        },
    }
}
