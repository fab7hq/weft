//! The conversations on screen: read, followed, and a subagent's own.

use super::*;

impl WeftDesktopApp {
    /// What History lists, read again for what moved.
    pub(crate) fn read_past(&mut self) {
        let Some(root) = self.history_of.clone() else { return };
        if let Some(c) = self.client_mut(&root) {
            let _ = c.reread("past", "", Then::Past);
        }
    }

    /// The ended session shown: its project, the number it goes by, and its
    /// harness.
    pub(super) fn past_shown(&self) -> Option<(&PathBuf, u32, String)> {
        let Some(ActiveSheet::SessionDetail { project, session }) = self.places.page() else {
            return None;
        };
        // One in no list, a team's step's, is named `harness/id`.
        let (key, harness) = match self.client(project)?.session(session) {
            Some(row) => (row.key(), row.harness.clone()),
            None => (session.clone(), session.split_once('/')?.0.to_string()),
        };
        Some((project, self.number_of(project, &Apart::Past(key))?, harness))
    }

    /// What was said in it.
    pub(super) fn past_talk(&self) -> Option<crate::gpui::Element> {
        let (project, pane, harness) = self.past_shown()?;
        let c = self.client(project)?;
        let items = self.store.conversations.get(&(project.clone(), pane));
        let (files, unfolded) = (&self.files, &self.unfolded_steps);
        Some(crate::panes_view::past_talk(c, pane, items, &harness, files, unfolded))
    }

    /// The number a conversation that is no pane's own goes by, where a
    /// pane's would be: counted down, so that no pane has it.
    pub(super) fn number_of(&self, root: &Path, whose: &Apart) -> Option<u32> {
        let at = self.store.apart.iter().position(|(r, a)| r == root && a == whose)?;
        Some(crate::files::APART - at as u32)
    }

    /// Whose conversation one of those numbers stands for.
    pub(super) fn apart(&self, pane: u32) -> Option<&Apart> {
        let at = crate::files::APART.checked_sub(pane)? as usize;
        self.store.apart.get(at).map(|(_, whose)| whose)
    }

    /// Read a conversation that is no pane's own, its newest page.
    pub(crate) fn read_apart(&mut self, root: &Path, whose: Apart) {
        if self.number_of(root, &whose).is_none() {
            self.store.apart.push((root.to_path_buf(), whose.clone()));
        }
        if let Some(pane) = self.number_of(root, &whose) {
            self.read_conversation(root, pane);
        }
    }

    /// The subagents whose conversations stand in place of their agents',
    /// while the agents still tell of them, each with its number.
    pub(crate) fn sub_agents(&self) -> HashMap<(PathBuf, u32), (u32, String)> {
        let shown = self.store.sub_agents.iter().filter_map(|((root, pane), id)| {
            let s = self.client(root)?.agent(*pane)?;
            weft_core::side::child(s, id, 0)?;
            let number = self.number_of(root, &Apart::Child { pane: *pane, id: id.clone() })?;
            Some(((root.clone(), *pane), (number, id.clone())))
        });
        shown.collect()
    }

    /// Whether a subagent's conversation stands in place of the one in front.
    pub(crate) fn sub_agent_in_front(&self) -> bool {
        self.active_tab().is_some_and(|t| self.sub_agents().contains_key(&(t.project, t.pane)))
    }

    /// Once a second, read what each shown conversation's file added, one
    /// read at a time for each: a message reaches the file after the agent
    /// moves, so a read on the move alone can miss it.
    pub fn follow_conversations(&mut self, now: std::time::Instant) {
        if self.store.followed_at.is_some_and(|at| now - at < FOLLOW_EVERY) {
            return;
        }
        self.store.followed_at = Some(now);
        for (root, pane) in self.shown_conversations() {
            let then = Then::Conversation { pane };
            let owed = self.client(&root).is_none_or(|c| c.owes(&then));
            // One never read is read as it is shown, and its file may come
            // later. A first read refused is asked again by the person.
            let refused = self.client(&root).is_some_and(|c| c.refused.contains_key(&then));
            if !owed && (self.store.conversations.contains_key(&(root.clone(), pane)) || !refused) {
                self.read_conversation(&root, pane);
            }
        }
    }

    /// Read again the conversation of each pane showing one.
    pub fn refresh_active_conversations(&mut self) {
        for (proj, pane) in self.shown_conversations() {
            self.read_conversation(&proj, pane);
        }
    }

    /// The conversations shown: each pane's agent in front, and the subagent
    /// opened in its place.
    pub(super) fn shown_conversations(&self) -> Vec<(PathBuf, u32)> {
        let groups = &self.state.panes.groups;
        let front = |g: &SavedTabGroup| {
            g.tabs.get(g.active_tab.min(g.tabs.len().saturating_sub(1))).cloned()
        };
        let subs = self.sub_agents();
        groups
            .iter()
            .filter_map(front)
            .filter(|t| self.client(&t.project).is_some_and(|c| c.agent(t.pane).is_some()))
            .map(|t| (t.project, t.pane))
            .flat_map(|key| {
                let sub = subs.get(&key).map(|(number, _)| (key.0.clone(), *number));
                std::iter::once(key).chain(sub)
            })
            .collect()
    }

    /// Read a pane's conversation: what was added since it was last read,
    /// or its newest page.
    pub(crate) fn read_conversation(&mut self, root: &Path, pane: u32) {
        let after =
            self.store.conversation_cursors.get(&(root.to_path_buf(), pane)).map(|c| c.1.clone());
        let whose = self.apart(pane).cloned();
        if let Some(client) = self.client_mut(root) {
            let _ = client.conversation(pane, whose, None, after);
        }
    }

    /// Read the page before a pane's conversation's first item, if there is one.
    pub(crate) fn read_older(&mut self, root: &Path, pane: u32) {
        let key = (root.to_path_buf(), pane);
        let Some(before) = self.store.conversation_cursors.get(&key).and_then(|c| c.0.clone())
        else {
            return;
        };
        let whose = self.apart(pane).cloned();
        if let Some(client) = self.client_mut(root) {
            let _ = client.conversation(pane, whose, Some(before), None);
        }
    }

    /// A conversation read: the newest page, an older page, or what the file
    /// added. A file replaced is read again from its newest page.
    pub(super) fn take_conversation(
        &mut self,
        root: &Path,
        pane: u32,
        older: bool,
        c: &serde_json::Value,
    ) {
        let key = (root.to_path_buf(), pane);
        if c["reset"] == true {
            self.store.conversation_cursors.remove(&key);
            return self.read_conversation(root, pane);
        }
        let items: Vec<Item> = serde_json::from_value(c["items"].clone()).unwrap_or_default();
        let cursor = |k: &str| c[k].as_str().map(str::to_string);
        let held = self.store.conversations.entry(key.clone()).or_default();
        match self.store.conversation_cursors.get_mut(&key) {
            Some((before, _)) if older => {
                held.splice(0..0, items);
                *before = cursor("before");
            }
            Some((_, after)) => {
                // One that changed since it was read comes again.
                for item in items {
                    match held.iter_mut().rev().find(|h| h.id == item.id) {
                        Some(was) => *was = item,
                        None => held.push(item),
                    }
                }
                if let Some(next) = cursor("after") {
                    *after = next;
                }
            }
            None if !older => {
                *held = items;
                if let Some(after) = cursor("after") {
                    self.store.conversation_cursors.insert(key, (cursor("before"), after));
                }
            }
            None => {}
        }
    }
}
