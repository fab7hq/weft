//! The message field of the agent in front, and the files it names.

use super::*;

impl WeftDesktopApp {
    /// The message field of the agent in front.
    pub fn message_field(&mut self) -> &mut TextField {
        let (project, pane) =
            self.active_tab().map_or_else(Default::default, |t| (t.project, t.pane));
        self.field_of(&project, pane)
    }

    /// The message field of one agent.
    pub(super) fn field_of(&mut self, project: &Path, pane: u32) -> &mut TextField {
        let key = (project.to_path_buf(), pane);
        self.typing.messages.entry(key).or_insert_with(|| TextField::new(Shape::Area))
    }

    /// The message field changed: an `@` word that starts asks the daemon
    /// for the project's files again, and lists them from the first.
    pub fn message_changed(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        if self.dialogs.menu == Some(Menu::Foot(crate::action::FootMenu::Ring)) {
            self.dialogs.menu = None;
        }
        let field = self.message_field();
        let at =
            weft_core::file_pick::mention_at(field.text(), field.cursor()).map(|(r, _)| r.start);
        if at != self.typing.file_pick.at {
            self.typing.file_pick = FilePick { at, ..FilePick::default() };
            if at.is_some()
                && let Some(c) = self.client_mut(&tab.project)
            {
                let _ = c.read("files", "", None, Then::Files);
            }
        }
    }

    /// The files the message field's `@` word lists, and the one picked:
    /// none while another field has the keyboard, or once Escape closed it.
    pub fn file_matches(&self) -> Option<(Vec<&str>, usize)> {
        if self.typing.focus != Focus::Message {
            return None;
        }
        let tab = self.active_tab()?;
        let field = self.typing.messages.get(&(tab.project.clone(), tab.pane))?;
        let (range, query) = weft_core::file_pick::mention_at(field.text(), field.cursor())?;
        if self.typing.file_pick.closed == Some(range.start) {
            return None;
        }
        let files = self.client(&tab.project)?.read.get(&Then::Files)?["files"].as_array()?;
        let files = files.iter().filter_map(serde_json::Value::as_str);
        let found = weft_core::file_pick::matches(files, query, weft_core::file_pick::SHOWN);
        let chosen = self.typing.file_pick.chosen.min(found.len().saturating_sub(1));
        (!found.is_empty()).then_some((found, chosen))
    }

    /// The `@` word at the caret, as `@path ` of the file picked.
    pub(super) fn pick_file(&mut self, path: &str) {
        let field = self.message_field();
        let Some((range, _)) = weft_core::file_pick::mention_at(field.text(), field.cursor())
        else {
            return;
        };
        field.replace(Some(range), &format!("@{path} "), false);
        self.message_changed();
    }

    /// What the agent in front's message field holds.
    pub(super) fn message_text(&self) -> &str {
        self.active_tab()
            .and_then(|t| self.typing.messages.get(&(t.project, t.pane)))
            .map_or("", TextField::text)
    }
}
