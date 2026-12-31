//! A terminal and the file viewer inside the window.

use super::*;

impl GpuiDesktopView {
    /// The terminals of these panes draw again, and only they: what the
    /// window shows around them did not change.
    pub(super) fn draw_terminals(&mut self, panes: &[(PathBuf, u32)], cx: &mut Context<Self>) {
        let shown: Vec<_> =
            panes.iter().filter_map(|p| self.terminals.borrow().get(p).cloned()).collect();
        for terminal in &shown {
            terminal.update(cx, |_, cx| cx.notify());
        }
        self.output_only |= !shown.is_empty();
    }

    /// The cell under `at` in a pane's terminal, `(row, col)` from 0.
    pub(super) fn cell_at(
        &self,
        project: &std::path::Path,
        pane: u32,
        at: Point<Pixels>,
    ) -> Option<(u16, u16)> {
        let guard = self.shared.lock().ok()?;
        let (origin, cell_width) = *guard.grids.get(&(project.to_path_buf(), pane))?;
        let row = (f32::from(at.y - origin.y) / crate::terminal_view::LINE_HEIGHT).max(0.0);
        let col = (f32::from(at.x - origin.x) / cell_width).max(0.0);
        Some((row as u16, col as u16))
    }

    /// Report a mouse act to the pane's program if it asked for that kind;
    /// whether it did.
    pub(super) fn report(
        &mut self,
        project: &std::path::Path,
        pane: u32,
        button: Button,
        act: Act,
        cell: (u16, u16),
    ) -> bool {
        let Ok(mut guard) = self.shared.lock() else { return false };
        let modes = guard.app.pane_view(project, pane).map(|p| p.modes()).unwrap_or_default();
        match terminal_input::mouse(button, act, cell, modes) {
            Some(bytes) => {
                guard.app.send_pane_input(project, pane, &bytes);
                true
            }
            None => false,
        }
    }

    /// The pointer on a terminal: to the program when it asked for the
    /// mouse, else drag selects and the wheel moves through history.
    pub(super) fn terminal_pointer(
        &self,
        d: Div,
        project: PathBuf,
        pane: u32,
        cx: &mut Context<Self>,
    ) -> Div {
        let (p1, p2, p3, p4) = (project.clone(), project.clone(), project.clone(), project);
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _window, cx| {
                let Some(cell) = this.cell_at(&p1, pane, e.position) else { return };
                if let Ok(mut guard) = this.shared.lock() {
                    guard.app.typing.focus = Focus::Terminal;
                }
                if !this.report(&p1, pane, Button::Left, Act::Press, cell) {
                    if let Ok(mut guard) = this.shared.lock()
                        && let Some(view) = guard.app.pane_view_mut(&p1, pane)
                    {
                        view.select_from(cell);
                    }
                    this.selecting = Some((p1.clone(), pane));
                }
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _window, cx| {
            if e.pressed_button != Some(MouseButton::Left) {
                return;
            }
            let Some(cell) = this.cell_at(&p2, pane, e.position) else { return };
            if this.selecting.as_ref() == Some(&(p2.clone(), pane)) {
                if let Ok(mut guard) = this.shared.lock()
                    && let Some(view) = guard.app.pane_view_mut(&p2, pane)
                {
                    view.select_to(cell);
                }
                cx.notify();
            } else {
                this.report(&p2, pane, Button::Left, Act::Drag, cell);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseUpEvent, _window, _cx| {
                if this.selecting.take().is_none()
                    && let Some(cell) = this.cell_at(&p3, pane, e.position)
                {
                    this.report(&p3, pane, Button::Left, Act::Release, cell);
                }
            }),
        )
        .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, _window, cx| {
            let dy = f32::from(e.delta.pixel_delta(px(crate::terminal_view::LINE_HEIGHT)).y);
            this.wheel_accum += dy;
            let lines = (this.wheel_accum / crate::terminal_view::LINE_HEIGHT).trunc() as i32;
            if lines == 0 {
                return;
            }
            this.wheel_accum -= lines as f32 * crate::terminal_view::LINE_HEIGHT;
            let cell = this.cell_at(&p4, pane, e.position).unwrap_or((0, 0));
            let button = if lines > 0 { Button::WheelUp } else { Button::WheelDown };
            let reported =
                (0..lines.unsigned_abs()).all(|_| this.report(&p4, pane, button, Act::Press, cell));
            if !reported
                && let Ok(mut guard) = this.shared.lock()
                && let Some(view) = guard.app.pane_view_mut(&p4, pane)
            {
                view.scroll(lines);
            }
            cx.notify();
        }))
    }

    /// The view of a pane's terminal, the same from draw to draw.
    pub(super) fn terminal_view(
        &self,
        project: &std::path::Path,
        pane: u32,
        cx: &mut Context<Self>,
    ) -> ::gpui::Entity<TerminalView> {
        let key = (project.to_path_buf(), pane);
        self.kept.borrow_mut().terminals.insert(key.clone());
        if let Some(view) = self.terminals.borrow().get(&key) {
            return view.clone();
        }
        let shared = Arc::clone(&self.shared);
        let view = cx.new(|_| TerminalView::new(shared, project.to_path_buf(), pane));
        self.terminals.borrow_mut().insert(key, view.clone());
        view
    }

    /// The view of the file a pane has open, the same from draw to draw;
    /// `None` when the file is no longer open.
    #[cfg(target_os = "macos")]
    pub(super) fn viewer_view(
        &self,
        id: u64,
        covered: bool,
        cx: &mut Context<Self>,
    ) -> Option<::gpui::Entity<crate::viewer::ViewerView>> {
        use crate::action::FileAct;
        use crate::viewer::{Ask, ViewerView};
        self.kept.borrow_mut().viewers.insert(id);
        let existing = self.viewers.borrow().get(&id).cloned();
        let view = match existing {
            Some(view) => view,
            None => {
                let (page, file) = {
                    let guard = self.shared.lock().ok()?;
                    let v = guard.app.files.get(id)?;
                    (v.page(), v.abs.clone())
                };
                let shared = Arc::clone(&self.shared);
                let asked = move |ask| {
                    if let Ok(mut guard) = shared.lock() {
                        guard.app.dispatch(match ask {
                            Ask::Reveal => FileAct::Reveal(id),
                            Ask::Close => FileAct::Close(id),
                            Ask::Refresh => FileAct::Refresh(id),
                        });
                        guard.dirty = true;
                    }
                };
                let light = palette::light();
                let view = cx.new(|_| ViewerView::new(&page, file, asked, light));
                self.viewers.borrow_mut().insert(id, view.clone());
                view
            }
        };
        view.update(cx, |v, _| v.covered = covered);
        Some(view)
    }

    /// The divider followed to where the pointer is, while it is dragged.
    pub(super) fn resize(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((from, width)) = self.resizing else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.resizing = None;
            return;
        }
        let to = (width + f32::from(e.position.x) - from).max(0.0);
        if let Ok(mut guard) = self.shared.lock() {
            guard.app.dispatch(crate::action::FileAct::Width(to.round() as u32));
        }
        cx.notify();
    }
}
