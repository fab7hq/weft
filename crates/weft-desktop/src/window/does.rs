//! What the window does for an action: a file picked, words copied, a menu.

use super::*;

impl GpuiDesktopView {
    /// Ask the system for a folder or a file, then hand it to `then`.
    pub(super) fn pick(
        &self,
        directories: bool,
        prompt: &str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut WeftDesktopApp, PathBuf) + 'static,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: Some(SharedString::from(prompt.to_string())),
        });
        let shared = Arc::clone(&self.shared);
        cx.spawn(async move |_, _| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
                && let Ok(mut guard) = shared.lock()
            {
                then(&mut guard.app, path);
                guard.dirty = true;
            }
        })
        .detach();
    }

    /// The system's file picker, for the message of the agent in front.
    pub(super) fn pick_files(&self, cx: &mut Context<Self>) {
        let front = self.shared.lock().ok().and_then(|g| g.app.front());
        let Some((project, pane)) = front else { return };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(weft_core::words::word("composer.add"))),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let given = paths.into_iter().map(Given::File).collect();
                let _ = this.update(cx, |this, cx| this.give(&project, pane, given, cx));
            }
        })
        .detach();
    }

    /// Files for an agent's message, from the picker, a paste or a drop.
    pub(super) fn give(
        &self,
        project: &Path,
        pane: u32,
        given: Vec<Given>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.app.give(project, pane, given);
        }
        cx.notify();
    }

    /// What was added since is made ready, and what is shown of the pictures
    /// that were sent, apart from the window: a photo takes a while.
    pub(super) fn make_ready(&self, cx: &mut Context<Self>) {
        let Ok(mut guard) = self.shared.lock() else { return };
        for path in guard.app.pictures_wanted() {
            let read = path.clone();
            let read = cx
                .background_spawn(async move { crate::added::shown(std::path::Path::new(&read)) });
            cx.spawn(async move |this, cx| {
                let shown = read.await;
                let _ = this.update(cx, |this, cx| {
                    if let Ok(mut guard) = this.shared.lock() {
                        guard.app.files.pictures.insert(path, shown);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(folder) = crate::added::folder() else { return };
        for (id, given) in std::mem::take(&mut guard.app.to_make_ready) {
            let folder = folder.clone();
            let made = cx.background_spawn(async move { crate::added::ready(given, &folder) });
            cx.spawn(async move |this, cx| {
                let made = made.await;
                let _ = this.update(cx, |this, cx| {
                    if let Ok(mut guard) = this.shared.lock() {
                        guard.app.made_ready(id, made);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The message copied says so for a moment, from the last time.
    pub(super) fn says_copied(&mut self, words: String, cx: &mut Context<Self>) {
        const MOMENT: Duration = Duration::from_millis(1500);
        self.copies += 1;
        let copy = self.copies;
        if let Ok(mut guard) = self.shared.lock() {
            guard.app.files.copied = Some(words);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MOMENT).await;
            let _ = this.update(cx, |this, cx| {
                if this.copies == copy
                    && let Ok(mut guard) = this.shared.lock()
                {
                    guard.app.files.copied = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A conversation scrolled to its end, and kept there as it grows.
    pub(super) fn to_its_end(&self, project: &std::path::Path, pane: u32) {
        let id = crate::panes_view::conversation_id(project, pane);
        let key = crate::gpui::scroll_key("pane conversation", &id);
        if let Some(listed) = self.lists.borrow().get(&key) {
            listed.state.scroll_to_end();
            listed.state.set_follow_mode(FollowMode::Tail);
        }
    }

    pub(super) fn dispatch_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        match &action {
            Action::Window(WindowAct::OpenProject) => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.app.dispatch(action.clone());
                }
                let prompt = weft_core::words::word("desktop.pick.project");
                return self.pick(true, prompt, cx, WeftDesktopApp::pick_project_path);
            }
            // A conversation's scroll is the window's; the terminal's is the app's.
            Action::Pane(PaneAct::ToEnd { project, pane }) => {
                self.to_its_end(project, *pane);
                cx.notify();
            }
            Action::Window(WindowAct::Copy(words)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(words.clone()));
                return self.says_copied(words.clone(), cx);
            }
            // Only a web page: a guide is a tool file's, which the person
            // installed but did not write.
            Action::Sheet(SheetAct::OpenGuide(url)) => {
                if url.starts_with("https://") {
                    cx.open_url(url);
                }
                return;
            }
            Action::Window(WindowAct::MicSettings) => {
                #[cfg(target_os = "macos")]
                cx.open_url(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
                );
                return;
            }
            Action::Pane(crate::action::PaneAct::AttachFile) => {
                return self.pick_files(cx);
            }
            Action::Sheet(SheetAct::Locate(harness)) => {
                let harness = harness.clone();
                let prompt =
                    weft_core::words::fill("desktop.pick.program", &[("harness", &harness)]);
                return self.pick(false, &prompt, cx, move |app, path| app.locate(&harness, &path));
            }
            _ => {}
        }
        let mut quit = false;
        if let Ok(mut guard) = self.shared.lock() {
            guard.app.dispatch(action);
            quit = guard.app.quit_requested;
        }
        if quit { cx.quit() } else { cx.notify() }
    }
}
