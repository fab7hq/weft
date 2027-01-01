//! The element tree drawn with GPUI.

use super::*;

/// Whether the box an element sits in has a width and a height the layout
/// gives it, and how it lays its children out.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) width: bool,
    pub(super) height: bool,
    pub(super) flex: bool,
    pub(super) row: bool,
}

/// The styles that place a box and size it in its parent; the rest draw it
/// and lay its children out.
pub(super) const PLACING: &[&str] = &[
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "flex",
    "flex-shrink",
    "align-self",
    "position",
    "inset",
    "top",
    "left",
    "right",
    "bottom",
    "z-index",
];

/// Whether an element's width and height are set by the box it sits in and
/// its own styles, never by what it holds: `(width, height)`.
pub(super) fn sized(el: &Element, parent_is_row: bool, parent: Room) -> (bool, bool) {
    let get = |k: &str| el.styles.iter().find(|(s, _)| s == k).map(|(_, v)| v.as_str());
    let stretched = get("align-self") == Some("stretch");
    // As the window draws it: a stretched box fills its parent across.
    let width_set = |has: bool| match get("width") {
        Some(v) if v.ends_with("px") => true,
        Some("100%") => has,
        Some(_) => false,
        None => stretched && !parent_is_row && has,
    };
    let height_set = |has: bool| match get("height") {
        Some(v) if v.ends_with("px") => true,
        Some("100%") => has,
        Some(_) => false,
        None => stretched && parent_is_row && has,
    };
    let (w, h) = (width_set(parent.width), height_set(parent.height));
    if get("position") == Some("absolute") {
        return match get("inset") {
            Some("0") => (parent.width, parent.height),
            _ => (w, h),
        };
    }
    if !parent.flex {
        // A block fills its parent's width; its height is what it holds.
        return (w || (get("width").is_none() && parent.width), h);
    }
    // `flex: 1` grows from nothing and may shrink to nothing: its share of
    // the room left, whatever it holds.
    let grows = get("flex").is_some_and(|v| v.starts_with('1'));
    let (main, cross) =
        if parent.row { (parent.width, parent.height) } else { (parent.height, parent.width) };
    let main = grows && main;
    let cross = stretched && cross;
    if parent.row { (w || main, h || cross) } else { (w || cross, h || main) }
}

/// The element at a part's path: `0` the root, `0/2/1` its third child's
/// second.
pub(super) fn at_path<'a>(root: &'a Element, path: &str) -> Option<&'a Element> {
    let mut steps = path.split('/');
    if steps.next() != Some("0") {
        return None;
    }
    steps.try_fold(root, |el, i| el.children.get(i.parse::<usize>().ok()?))
}

/// Whether a box holds what is read when it is drawn, not from its element:
/// a text field's words, what shows only away from a scroll's end or under
/// the pointer, a file's page that hides while a tab is dragged. Such a box is
/// never a part.
pub(super) fn reads_as_drawn(el: &Element) -> bool {
    el.field.is_some()
        || el.ends.is_some()
        || el.on_point
        || el.off_point
        || el.tag == "viewer"
        || el.children.iter().any(reads_as_drawn)
}

/// Whether a pane's terminal is in an element or under it.
pub(super) fn holds_terminal(el: &Element) -> bool {
    el.tag == "terminal" || el.children.iter().any(holds_terminal)
}

/// A part's box as drawn inside its place: every style but those that place
/// it, filling the place.
pub(super) fn filling(el: &Element) -> Element {
    let mut inner = el.clone();
    inner.styles.retain(|(k, _)| !PLACING.contains(&k.as_str()));
    inner.ends = None;
    inner.style("width", "100%").style("height", "100%")
}

/// Text of more than one line, or kept as written: each line on its own, and
/// whether it stays on one line rather than wrapping. `None` for text that
/// flows as it is.
pub(super) fn text_lines(t: &str, pre: bool, nowrap: bool) -> Option<Vec<(&str, bool)>> {
    (pre || t.contains('\n')).then(|| t.split('\n').map(|line| (line, nowrap)).collect())
}

impl GpuiDesktopView {
    /// An element as GPUI draws it; one with a `z-index` is painted after
    /// everything else, over what follows it, where it is laid out. `room`
    /// is the box it sits in, while its parts are still to be found.
    pub(super) fn build_gpui_element(
        &self,
        el: &Element,
        parent_text: InheritedText,
        parent_is_row: bool,
        path: &str,
        room: Option<Room>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let built = self.build_gpui_box(el, parent_text, parent_is_row, path, room, cx);
        match el.styles.iter().find(|(k, _)| k == "z-index") {
            Some((_, z)) => {
                ::gpui::deferred(built).with_priority(z.parse().unwrap_or(1)).into_any_element()
            }
            None => built,
        }
    }

    /// A box that holds no terminal and takes its size from around it, as a
    /// view of its own: laid out in its place from its own placing styles,
    /// and drawn inside from the rest.
    pub(super) fn part(
        &self,
        el: &Element,
        parent_text: InheritedText,
        parent_is_row: bool,
        path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut place = gpui_div();
        for (k, v) in el.styles.iter().filter(|(k, _)| PLACING.contains(&k.as_str())) {
            place = style(place, k, v).unwrap_or_else(|d| d);
        }
        place = stretched(place, el, parent_is_row);
        let placing: StyleRefinement = Styled::style(&mut place).clone();

        self.kept.borrow_mut().parts.insert(path.to_string());
        let existing = self.parts.borrow().get(path).cloned();
        let part = match existing {
            // Touched on every draw, built or not: the window is told of a
            // part only when its last draw touched it.
            Some(part) => {
                let filled = self.rebuilding.get().then(|| filling(el));
                part.update(cx, |p, _| {
                    if let Some(el) = filled {
                        (p.el, p.text) = (el, parent_text);
                    }
                });
                part
            }
            None => {
                let desktop = cx.weak_entity();
                let (el, path) = (filling(el), path.to_string());
                let part = cx.new(|_| Part {
                    desktop,
                    el,
                    text: parent_text,
                    path: path.clone(),
                    drawn: 0,
                });
                self.parts.borrow_mut().insert(path, part.clone());
                part
            }
        };
        if self.read_aloud.get() {
            return place.child(part).into_any_element();
        }
        part.cached(placing).into_any_element()
    }

    /// A conversation's list, kept from frame to frame under `key`: it opens
    /// at its end and follows what comes until the person scrolls up, and a
    /// page read in above keeps the place. Only the blocks in sight are laid
    /// out, so a long conversation scrolls as a short one does; a block that
    /// changed is measured again, the others keep their heights.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn listed(
        &self,
        el: &Element,
        key: &str,
        text: InheritedText,
        path: &str,
        older: Action,
        gap: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut lists = self.lists.borrow_mut();
        let listed = lists.entry(key.to_string()).or_insert_with(|| {
            let state = ListState::new(0, ListAlignment::Bottom, px(600.0));
            state.set_follow_mode(FollowMode::Tail);
            let (shared, desktop, key) =
                (Arc::clone(&self.shared), cx.weak_entity(), key.to_string());
            state.set_scroll_handler(move |e, _window, cx| {
                // At its top, the page before it is read.
                if e.is_scrolled
                    && e.visible_range.start == 0
                    && let Ok(mut guard) = shared.lock()
                {
                    guard.app.dispatch(older.clone());
                }
                // Scrolled, it draws again, and the window around it with it:
                // the window's tree is as it was.
                let _ = desktop.update(cx, |this, _| this.output_only = true);
                // What is drawn over it changes only at its end, asked once
                // the scroll is done: the list holds its state while it scrolls.
                let (desktop, key) = (desktop.clone(), key.clone());
                cx.defer(move |cx| {
                    let _ = desktop.update(cx, |this, cx| {
                        let was = this.drawn_at_end.borrow().get(&key).copied();
                        if was.is_none_or(|drawn| drawn != this.at_its_end(&key)) {
                            cx.notify();
                        }
                    });
                });
            });
            Listed { state, blocks: Rc::default(), text: Rc::new(Cell::new(text)) }
        });
        listed.text.set(text);
        let pieces = self.picks.draws(key);
        {
            // The blocks that changed: what lies between the same first ones
            // and the same last ones.
            let mut blocks = listed.blocks.borrow_mut();
            let new = &el.children;
            let first = blocks.iter().zip(new).take_while(|(a, b)| a == b).count();
            let last = blocks[first..]
                .iter()
                .rev()
                .zip(new[first..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            if first < blocks.len().max(new.len()) {
                let changed = first..blocks.len() - last;
                let picked = self.picks.picked.take();
                self.picks.picked.replace(picked.and_then(|(k, p)| {
                    if k != key {
                        return Some((k, p));
                    }
                    let became = &new[first..new.len() - last];
                    Some((k, p.follow(changed.clone(), &blocks, became)?))
                }));
                listed.state.splice(changed, new.len() - first - last);
                *blocks = new.clone();
            }
        }
        let (blocks, text, base) =
            (Rc::clone(&listed.blocks), Rc::clone(&listed.text), path.to_string());
        let desktop = cx.weak_entity();
        let key = key.to_string();
        // Each block as wide as the list, laid out on its own.
        let room = Room { width: true, height: false, flex: true, row: false };
        ::gpui::list(listed.state.clone(), move |ix, _window, cx| {
            let block = blocks.borrow().get(ix).cloned();
            let built = block.zip(desktop.upgrade()).map(|(block, desktop)| {
                let at = format!("{base}/{ix}");
                desktop.update(cx, |view, cx| {
                    view.picks.builds(&key, ix, &at, &pieces);
                    let built =
                        view.build_gpui_element(&block, text.get(), false, &at, Some(room), cx);
                    view.picks.built();
                    built
                })
            });
            let mut row = gpui_div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .group(SharedString::from(format!("{key} {ix}")));
            if ix > 0 {
                row = row.pt(px(gap));
            }
            row.children(built).into_any_element()
        })
        .w_full()
        .flex_1()
        .into_any_element()
    }

    /// Whether a conversation's list, or another scroll, is at its end.
    pub(super) fn at_its_end(&self, key: &str) -> bool {
        if let Some(listed) = self.lists.borrow().get(key) {
            // Followed, it is at its end; scrolled up, only when it knows it
            // is back there.
            return listed.state.is_following_tail()
                || listed.state.is_scrolled_to_end() == Some(true);
        }
        self.scrolls.borrow().get(key).is_none_or(|(h, _)| at_end(h))
    }

    /// The part of the window that holds `path` is drawn once more after this
    /// frame. A scroll learns its width as it is first drawn, too late to
    /// scroll by it, and what holds it is not drawn again until it changes.
    pub(super) fn draw_again(path: &str, cx: &mut Context<Self>) {
        let (view, path) = (cx.weak_entity(), path.to_string());
        cx.defer(move |cx| {
            let _ = view.update(cx, |view, cx| {
                let parts = view.parts.borrow();
                let holds = |p: &str| {
                    path.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with('/'))
                };
                match parts.iter().filter(|(p, _)| holds(p)).max_by_key(|(p, _)| p.len()) {
                    Some((_, part)) => part.update(cx, |_, cx| cx.notify()),
                    None => cx.notify(),
                }
            });
        });
    }

    /// The scroll of an element that keeps its child `at` in view: scrolled
    /// to it when it first shows, whenever another is picked, whenever the
    /// one picked is `called` something else, as its size changes with it, and
    /// whenever the element's width changes, and left where the person scrolls
    /// it otherwise. Also whether it was scrolled to it now.
    pub(super) fn shown_scroll(
        &self,
        key: &str,
        at: usize,
        called: Option<&str>,
    ) -> (ScrollHandle, bool) {
        let mut scrolls = self.scrolls.borrow_mut();
        let (handle, shown) = scrolls.entry(key.to_string()).or_default();
        let now = format!("{at} {called:?} {:?}", handle.bounds().size.width);
        let moved = shown.as_deref() != Some(now.as_str());
        if moved {
            handle.scroll_to_item(at);
            *shown = Some(now);
        }
        (handle.clone(), moved)
    }
}
