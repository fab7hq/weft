//! The window's start, and the threads that keep each project connected.

use super::*;

/// How long a window waits for a daemon to listen again before it ends:
/// long enough for a login service to start a crashed one again.
pub(super) const LOST_FOR: Duration = Duration::from_secs(30);

/// Connect every project that is not connected, off the shared lock, until
/// the window quits. One that would not connect waits longer each time, up
/// to half a minute, before it is tried again. One whose daemon went is
/// opened again only on a daemon that listens: never one this window starts,
/// since the person may have stopped it.
pub(super) fn keep_connected(shared: Arc<Mutex<SharedState>>) {
    let mut waits: HashMap<PathBuf, (std::time::Instant, Duration)> = HashMap::new();
    let mut lost_since: Option<std::time::Instant> = None;
    loop {
        let (targets, own) = match shared.lock() {
            Ok(guard) if !guard.app.quit_requested => {
                (guard.app.disconnected(), guard.app.wants_own_link())
            }
            _ => return,
        };
        // With no project listed, Weft's own link: Updates needs no project.
        if let Some(start) = own
            && let Ok(client) = ProjectClient::machine(&weft_proto::socket_path(), start)
            && let Ok(mut guard) = shared.lock()
        {
            guard.app.integrate_own_link(client);
            guard.dirty = true;
        }
        if !targets.iter().any(|(_, lost)| *lost) {
            lost_since = None;
        }
        let now = std::time::Instant::now();
        for (root, lost) in targets {
            if waits.get(&root).is_some_and(|(next, _)| now < *next) {
                continue;
            }
            let opened = if lost {
                match ProjectClient::again(&weft_proto::socket_path(), &root, 28, 100) {
                    Again::Back(client) => Ok(*client),
                    Again::Waiting => {
                        if lost_since.get_or_insert(now).elapsed() >= LOST_FOR {
                            if let Ok(mut guard) = shared.lock() {
                                guard.app.session_ended();
                            }
                            return;
                        }
                        continue;
                    }
                    Again::Newer(_) if start_newer(&shared) => return,
                    Again::Newer(why) | Again::Refused(why) => Err(why),
                }
            } else {
                ProjectClient::open(&root, 28, 100).map_err(|e| e.to_string())
            };
            match opened {
                Ok(client) => {
                    waits.remove(&root);
                    if let Ok(mut guard) = shared.lock() {
                        guard.app.integrate_connected_client(client);
                        guard.dirty = true;
                    }
                }
                Err(why) => {
                    if let Ok(mut guard) = shared.lock() {
                        guard.app.not_opened(&root, &why);
                    }
                    let wait = waits.get(&root).map_or(Duration::from_secs(1), |(_, w)| {
                        (*w * 2).min(Duration::from_secs(30))
                    });
                    waits.insert(root, (std::time::Instant::now() + wait, wait));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// What a Linux desktop knows the window by: its entry's `StartupWMClass`,
/// which gives the launcher and the dock Weft's icon.
pub const APP_ID: &str = "weft-desktop";

/// A newer Weft took the daemon over: open its app in place of this one,
/// which goes. Whether there was one to open.
pub(super) fn start_newer(shared: &Mutex<SharedState>) -> bool {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return false };
    let Some(weft) = crate::daemon::newer_weft(&home) else { return false };
    hand_over(shared, || crate::daemon::open_app_of(&weft).is_ok())
}

/// Go, for the app `open` starts: this one's state written first, so the
/// newer one opens to it. Whether it started.
pub(super) fn hand_over(shared: &Mutex<SharedState>, open: impl FnOnce() -> bool) -> bool {
    write_state(shared);
    let Ok(mut guard) = shared.lock() else { return false };
    // The newer app listens where this one did.
    guard.instance = None;
    if !open() {
        return false;
    }
    guard.app.quit_requested = true;
    true
}

/// Write the desktop's state when it changed, outside the shared lock.
pub(super) fn write_state(shared: &Mutex<SharedState>) {
    let unsaved = shared.lock().ok().and_then(|mut g| g.app.unsaved_state());
    if let Some((home, state)) = unsaved {
        let _ = crate::app::save_state_to_home(&home, &state);
    }
}

/// Run the desktop window and its event loop until the person quits.
pub fn run_interactive(mut app: WeftDesktopApp) -> Result<()> {
    if app.state.open_projects.is_empty()
        && let Ok(cwd) = std::env::current_dir()
        && (cwd.join(".git").exists() || cwd.join(".fab7").exists())
    {
        app.open_project_path(cwd);
    }

    let initial_bounds = app.state.settings.window_bounds.unwrap_or(WindowBounds {
        x: 120.0,
        y: 80.0,
        width: 1280.0,
        height: 820.0,
    });

    let shared = Arc::new(Mutex::new(SharedState {
        app,
        dirty: true,
        grids: HashMap::new(),
        instance: None,
        raise: false,
        output: Vec::new(),
    }));
    hear_later_starts(&shared);

    let connecting = Arc::clone(&shared);
    std::thread::spawn(move || keep_connected(connecting));
    let pumping = Arc::clone(&shared);
    std::thread::spawn(move || keep_pumping(&pumping));

    gpui_platform::application()
        .with_assets(Pictures)
        .run(move |cx: &mut App| open_window(&shared, initial_bounds, cx));

    Ok(())
}

/// An app started after this one hands its project over and ends.
fn hear_later_starts(shared: &Arc<Mutex<SharedState>>) {
    let handing = Arc::clone(shared);
    let instance = crate::instance::listen(&crate::instance::socket_path(), move |project| {
        if let Ok(mut guard) = handing.lock() {
            if let Some(dir) = project {
                guard.app.open_project_path(dir);
            }
            guard.raise = true;
            guard.dirty = true;
        }
    });
    if let Ok(mut guard) = shared.lock() {
        guard.instance = instance.ok();
    }
}

/// What the daemon sends, taken every 35 ms until the window quits: nothing
/// here waits for it.
fn keep_pumping(shared: &Mutex<SharedState>) {
    loop {
        std::thread::sleep(Duration::from_millis(35));
        {
            let Ok(mut guard) = shared.lock() else { break };
            if guard.app.quit_requested {
                break;
            }
            let redraw = guard.app.pump();
            guard.dirty |= redraw.window;
            for t in redraw.terminals {
                if !guard.output.contains(&t) {
                    guard.output.push(t);
                }
            }
        }
        write_state(shared);
    }
}

/// Open the main window at `at` and bring it in front. The app ends when it
/// closes, or when it would not open.
fn open_window(shared: &Arc<Mutex<SharedState>>, at: WindowBounds, cx: &mut App) {
    crate::fonts::load(cx);
    // A notice the person opens brings its agent in front.
    let answering = Arc::clone(shared);
    cx.on_system_notification_response(move |response, cx| {
        if let Ok(mut guard) = answering.lock() {
            guard.app.open_notice(&response.tag);
            guard.dirty = true;
        }
        cx.activate(true);
    });
    // The main window closing ends the app.
    let main_id: Rc<Cell<Option<WindowId>>> = Rc::default();
    let closing = Rc::clone(&main_id);
    cx.on_window_closed(move |cx, id| {
        if cx.windows().is_empty() || closing.get() == Some(id) {
            cx.quit();
        }
    })
    .detach();

    let bounds = Bounds {
        origin: point(px(at.x), px(at.y)),
        size: size(px(at.width.max(960.0)), px(at.height.max(640.0))),
    };
    let view_shared = Arc::clone(shared);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(GpuiWindowBounds::Windowed(bounds)),
            // Half of a laptop's screen: the list, and one conversation that
            // can still be read.
            window_min_size: Some(size(px(720.), px(480.))),
            app_id: Some(APP_ID.into()),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| main_view(view_shared, window, cx)),
    );
    match opened {
        Ok(main) => {
            main_id.set(Some(main.window_id()));
            cx.activate(true)
        }
        Err(e) => {
            eprintln!("weft-desktop: {e}");
            cx.quit();
        }
    }
}

/// The main window's view, told when the window or the app around it changes.
fn main_view(
    shared: Arc<Mutex<SharedState>>,
    window: &mut Window,
    cx: &mut Context<GpuiDesktopView>,
) -> GpuiDesktopView {
    let view = GpuiDesktopView::new(Arc::clone(&shared), window, cx);

    cx.observe_window_bounds(window, |this: &mut GpuiDesktopView, window, _cx| {
        this.stale = true;
        // It is opened by its content's size, which a title bar is not in.
        let (at, size) = (window.bounds().origin, window.viewport_size());
        // Each pane's terminal sizes itself from its own rectangle.
        if let Ok(mut guard) = this.shared.lock() {
            guard.app.set_window_bounds(
                f32::from(at.x),
                f32::from(at.y),
                f32::from(size.width),
                f32::from(size.height),
            );
        }
    })
    .detach();

    // The system's appearance changed: with System chosen, so does Weft's.
    cx.observe_window_appearance(window, |this: &mut GpuiDesktopView, _, cx| {
        this.stale = true;
        cx.notify();
    })
    .detach();

    cx.on_app_quit(|this: &mut GpuiDesktopView, _cx| {
        leave(&this.shared);
        async {}
    })
    .detach();

    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(30)).await;
            if !follow(&shared, &this, cx) {
                break;
            }
        }
    })
    .detach();

    view
}

/// Leaving: each project's queued calls are written before the window goes.
fn leave(shared: &Mutex<SharedState>) {
    let mut clients = match shared.lock() {
        Ok(mut guard) => {
            guard.app.quit_requested = true;
            guard.instance = None;
            std::mem::take(&mut guard.app.store.clients)
        }
        Err(_) => Vec::new(),
    };
    write_state(shared);
    for c in &mut clients {
        c.detach();
    }
}

/// Show what changed since the window last looked: a new start, files to
/// open, notices, and what to draw again. Whether the window stays.
fn follow(
    shared: &Arc<Mutex<SharedState>>,
    view: &WeakEntity<GpuiDesktopView>,
    cx: &mut ::gpui::AsyncApp,
) -> bool {
    let (dirty, output, quit, notices, raise) = match shared.lock() {
        Ok(mut guard) => (
            std::mem::take(&mut guard.dirty),
            std::mem::take(&mut guard.output),
            guard.app.quit_requested,
            guard.app.take_notices(),
            std::mem::take(&mut guard.raise),
        ),
        Err(_) => (false, Vec::new(), true, Vec::new(), false),
    };
    if raise {
        cx.update(|cx| cx.activate(true));
    }
    follow_files(shared, cx);
    for n in notices {
        cx.update(|cx| {
            cx.show_system_notification(SystemNotification {
                tag: n.tag.into(),
                title: n.title.into(),
                body: SharedString::default(),
                actions: Vec::new(),
            })
        });
    }
    if quit {
        cx.update(|cx| cx.quit());
        return false;
    }
    // Output alone draws its panes' terminals, not the window.
    let drawn = if dirty {
        view.update(cx, |_, cx| cx.notify())
    } else if !output.is_empty() {
        view.update(cx, |view, cx| view.draw_terminals(&output, cx))
    } else {
        Ok(())
    };
    drawn.is_ok()
}

/// What the files the person opened ask of the machine: a file handed to
/// its own app, or shown in its file manager.
pub(super) fn follow_files(shared: &Arc<Mutex<SharedState>>, cx: &mut ::gpui::AsyncApp) {
    let Ok(mut guard) = shared.lock() else { return };
    let outside = std::mem::take(&mut guard.app.files.outside);
    let reveal = std::mem::take(&mut guard.app.files.reveal);
    drop(guard);
    for path in outside {
        cx.update(|cx| cx.open_with_system(&path));
    }
    for path in reveal {
        cx.update(|cx| cx.reveal_path(&path));
    }
}
