//! A key, and what it does where the person is.

use super::*;

/// The text field `which` names, when it is one and is there.
pub(super) fn field(app: &mut WeftDesktopApp, which: Focus) -> Option<&mut TextField> {
    match which {
        Focus::Search => Some(&mut app.typing.search),
        Focus::Message => Some(app.message_field()),
        Focus::Request(part) => app.request_field(part),
        Focus::Setting => app.setting_field_mut(),
        Focus::SealWords => app.seal_words_mut(),
        Focus::TeamRow => Some(&mut app.team.row),
        Focus::Terminal | Focus::Button => None,
    }
}

/// The field that has the keyboard, if one has.
pub(super) fn focused(app: &mut WeftDesktopApp) -> Option<&mut TextField> {
    let which = app.typing.focus;
    field(app, which)
}

/// A key as the text key table names it: `ctrl-alt-shift-cmd-key`.
pub(super) fn chord(ks: &::gpui::Keystroke) -> String {
    let m = ks.modifiers;
    let mut c = String::new();
    for (on, name) in
        [(m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-"), (m.platform, "cmd-")]
    {
        if on {
            c.push_str(name);
        }
    }
    c.push_str(&ks.key);
    c
}

impl GpuiDesktopView {
    /// A key pressed in the window: the first of what is there that has a use
    /// for it takes it.
    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let typing =
            self.shared.lock().map(|g| g.app.typing.focus != Focus::Terminal).unwrap_or(false);
        let shortcut = keys::shortcut(System::this(), &chord(ks));
        let in_fields = shortcut.is_some_and(Shortcut::in_fields);

        // A key the file's page had and did not use is the page's, not the
        // agent's or a field's; the window's own shortcuts still work.
        #[cfg(target_os = "macos")]
        if !self.viewers.borrow().is_empty() && crate::viewer::page_has_keys(window) {
            cx.stop_propagation();
            if !in_fields {
                return;
            }
        }
        if self.copy_key(ks, shortcut, cx) {
            return;
        }

        // Tab, the arrows, Enter and Escape work the buttons and lists that
        // show, unless an input method composes or the file list takes them.
        let pressed = self.shared.lock().ok().and_then(|g| g.app.pressed(&chord(ks)));
        if let Some(act) = pressed {
            cx.stop_propagation();
            return self.dispatch_action(act, window, cx);
        }
        let worked = self.shared.lock().is_ok_and(|mut g| {
            let composing = focused(&mut g.app).is_some_and(|f| f.marked.is_some());
            !composing && g.app.file_matches().is_none() && g.app.key(&chord(ks))
        });
        if worked {
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // A text field takes its keys from the table; a character goes on to
        // the window's text input, which an input method composes. The
        // window's own shortcuts still work there.
        if typing && (self.typing_key(event, cx) || !in_fields) {
            return;
        }
        match shortcut {
            Some(s) => self.shortcut(s, window, cx),
            None => self.terminal_key(ks, cx),
        }
    }

    /// Words picked in a conversation, copied by the system's own copy keys;
    /// whether they were. In a terminal Linux's are the agent's.
    fn copy_key(
        &mut self,
        ks: &::gpui::Keystroke,
        shortcut: Option<Shortcut>,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_terminal = self.shared.lock().is_ok_and(|g| g.app.typing_in_terminal());
        let copies = shortcut == Some(Shortcut::Copy)
            || (!in_terminal
                && weft_core::text_keys::edit(System::this(), &chord(ks))
                    == Some(weft_core::text_keys::Edit::Copy));
        if copies && let Some(words) = self.picked_words() {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(words));
            return true;
        }
        false
    }

    /// A key while a text field has the keyboard, for its file list or for
    /// the field; whether the file list took it, which ends it.
    fn typing_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.file_pick_key(event, cx) {
            cx.stop_propagation();
            return true;
        }
        if self.field_key(event, cx) {
            cx.stop_propagation();
            // One thing is picked at a time: words in the field now.
            let picks = self
                .shared
                .lock()
                .is_ok_and(|mut g| focused(&mut g.app).is_some_and(|f| !f.selection().is_empty()));
            if picks {
                self.unpick(cx);
            }
        }
        false
    }

    /// What one of the window's own shortcuts does.
    fn shortcut(&mut self, shortcut: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        let act = match shortcut {
            Shortcut::Quit => WindowAct::RequestQuit,
            Shortcut::OpenProject => WindowAct::OpenProject,
            Shortcut::ToggleList => WindowAct::ToggleSidebar,
            Shortcut::Settings => WindowAct::OpenSettings,
            s @ (Shortcut::Eval | Shortcut::NextWaiting | Shortcut::Terminal) => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.app.shortcut(s);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Shortcut::Copy => {
                let text = self.shared.lock().ok().and_then(|mut guard| {
                    guard.app.active_pane_view_mut().and_then(|p| p.selection_text())
                });
                if let Some(text) = text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                return;
            }
            Shortcut::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                    && let Ok(mut guard) = self.shared.lock()
                {
                    let bracketed =
                        guard.app.active_pane_view_mut().is_some_and(|p| p.bracketed_paste());
                    let bytes = terminal_input::paste(&text, bracketed);
                    guard.app.send_active_pane_input(&bytes);
                }
                return;
            }
        };
        self.dispatch_action(act.into(), window, cx);
    }

    /// A key for the terminal in front, sent as its program's modes say.
    fn terminal_key(&mut self, ks: &::gpui::Keystroke, cx: &mut Context<Self>) {
        let mods = ks.modifiers;
        let held = Held {
            shift: mods.shift,
            alt: mods.alt,
            control: mods.control,
            platform: mods.platform,
        };
        if let Ok(mut guard) = self.shared.lock() {
            let modes = guard.app.active_pane_view_mut().map(|p| p.modes()).unwrap_or_default();
            if let Some(bytes) = terminal_input::key(&ks.key, ks.key_char.as_deref(), held, modes) {
                guard.app.send_active_pane_input(&bytes);
            }
        }
        cx.notify();
    }

    /// A key for the message field's file list while it shows: Up and Down
    /// move in it, Enter and Tab pick, Escape closes it; whether it was one.
    pub(super) fn file_pick_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Ok(mut guard) = self.shared.lock() else { return false };
        let Some((found, chosen)) = guard.app.file_matches() else { return false };
        let picked = found[chosen].to_string();
        let act = match chord(&event.keystroke).as_str() {
            "up" => crate::action::PaneAct::MoveFilePick(-1),
            "down" => crate::action::PaneAct::MoveFilePick(1),
            "enter" | "tab" => crate::action::PaneAct::PickFile(picked),
            "escape" => crate::action::PaneAct::CloseFilePick,
            _ => return false,
        };
        guard.app.dispatch(act);
        cx.notify();
        true
    }

    /// A key in the focused text field, as the key table says; whether it was one.
    pub(super) fn field_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Ok(mut guard) = self.shared.lock() else { return false };
        let which = guard.app.typing.focus;
        let Some(f) = field(&mut guard.app, which) else { return false };
        // While an input method composes, its keys are its own.
        if f.marked.is_some() {
            return false;
        }
        let Some(outcome) = f.key(&chord(&event.keystroke)) else { return false };
        match outcome {
            Outcome::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Outcome::Paste => {
                let copied = cx.read_from_clipboard();
                let given = copied.as_ref().filter(|_| which == Focus::Message).map(given);
                match given.filter(|g| !g.is_empty()).zip(guard.app.front()) {
                    Some((given, (project, pane))) => guard.app.give(&project, pane, given),
                    None => {
                        if let Some(text) = copied.and_then(|item| item.text())
                            && let Some(f) = field(&mut guard.app, which)
                        {
                            f.paste(&text);
                        }
                    }
                }
            }
            Outcome::Send => match which {
                Focus::Message => guard.app.dispatch(crate::action::PaneAct::SendMessage),
                Focus::Setting => guard.app.dispatch(SheetAct::CommitSetting),
                Focus::SealWords => guard.app.dispatch(crate::action::BarAct::SealNext),
                Focus::TeamRow => guard.app.dispatch(TeamAct::SendRow),
                _ => {}
            },
            // Escape leaves the field.
            Outcome::Leave => {
                guard.app.typing.focus = Focus::Terminal;
                guard.app.settle();
            }
            Outcome::Changed | Outcome::Nothing => {}
        }
        guard.app.typed();
        cx.notify();
        true
    }
}
