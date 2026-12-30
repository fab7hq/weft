//! A slider: pressed or dragged along, it shows the level under the pointer,
//! and does what that level does as it is let go.

use super::*;

/// The level of `of` at `x` along a slider `wide` across: past an end, the
/// end's.
fn level_at(x: f32, wide: f32, of: usize) -> usize {
    let at = (x / wide.max(1.0) * of as f32).floor().max(0.0) as usize;
    at.min(of.saturating_sub(1))
}

impl GpuiDesktopView {
    /// Hears the pointer over the slider `el`, and wherever it goes while the
    /// slider is held.
    pub(super) fn slides(el: &Element, cx: &mut Context<Self>) -> impl IntoElement {
        let levels: Vec<Action> = el.children.iter().filter_map(|c| c.action.clone()).collect();
        let view = cx.weak_entity();
        ::gpui::canvas(
            |_, _, _| (),
            move |on, _, window, _| {
                let of = levels.len();
                let at = move |p: Point<Pixels>| {
                    level_at(f32::from(p.x - on.left()), f32::from(on.size.width), of)
                };
                let pressed = view.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    let here = e.button == MouseButton::Left && on.contains(&e.position);
                    if phase == ::gpui::DispatchPhase::Bubble && here {
                        // What is under the panel does not hear it.
                        cx.stop_propagation();
                        let _ = pressed.update(cx, |this, cx| {
                            this.sliding = true;
                            this.slide_to(Some(at(e.position)), cx);
                        });
                    }
                });
                let moved = view.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != ::gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let _ = moved.update(cx, |this, cx| {
                        if !this.sliding {
                            return;
                        }
                        // Let go of where the window did not hear it: nothing is picked.
                        let held = e.pressed_button == Some(MouseButton::Left);
                        this.sliding = held;
                        this.slide_to(held.then(|| at(e.position)), cx);
                    });
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase != ::gpui::DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let level = levels.get(at(e.position)).cloned();
                    let _ = view.update(cx, |this, cx| {
                        if !std::mem::take(&mut this.sliding) {
                            return;
                        }
                        this.slide_to(None, cx);
                        if let Some(level) = level {
                            this.click(level, window, cx);
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn slide_to(&mut self, level: Option<usize>, cx: &mut Context<Self>) {
        let Ok(mut guard) = self.shared.lock() else { return };
        if guard.app.dialogs.level != level {
            guard.app.dialogs.level = level;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::level_at;

    #[test]
    fn a_slider_picks_the_level_under_the_pointer_and_an_end_past_it() {
        let at = |x| level_at(x, 200.0, 4);
        assert_eq!(
            [at(-30.0), at(0.0), at(49.0), at(51.0), at(199.0), at(900.0)],
            [0, 0, 0, 1, 3, 3]
        );
        assert_eq!(level_at(5.0, 0.0, 0), 0);
    }
}
