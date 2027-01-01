//! The desktop's window: its event loop, the threads that connect to the
//! daemon and take what it sends, and the element tree drawn with GPUI.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ::gpui::{
    AccessibleAction, Animation, AnimationExt, AnyElement, App, Bounds, BoxShadow, ClipboardEntry,
    ClipboardItem, Context, CursorStyle, Div, ElementId, EntityInputHandler, ExternalPaths,
    FocusHandle, Focusable, FollowMode, FontWeight, IntoElement, KeyDownEvent, ListAlignment,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PathPromptOptions, Pixels, Point, Render, Rgba, Role, ScrollHandle, ScrollWheelEvent,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, SystemNotification,
    UTF16Selection, WeakEntity, Window, WindowBounds as GpuiWindowBounds, WindowId, WindowOptions,
    div as gpui_div, point, prelude::*, px, relative, rgba, size,
};
use anyhow::Result;
use weft_core::state::WindowBounds;
use weft_core::text_keys::System;

use crate::action::{Action, Focus, PaneAct, SheetAct, TeamAct, WindowAct};
use crate::added::Given;
use crate::app::WeftDesktopApp;
use crate::daemon::{Again, ProjectClient};
use crate::gpui::{Element, palette};
use crate::keys::{self, Shortcut};
use crate::panes_view::TabDrag;
use crate::terminal_input::{self, Act, Button, Held};
use crate::terminal_view::TerminalView;
use crate::text_field::{Outcome, TextField};
use crate::text_input::{self as field_view, FieldElement, Look, Painted};

mod picking;
mod sliding;
use picking::Picks;

mod boxes;
mod connect;
mod draw;
mod fields;
mod pressed;
mod styles;
mod terminals;
#[cfg(test)]
mod tests;

use boxes::*;
pub use connect::*;
use draw::*;
use pressed::*;
use styles::*;

mod does;

pub(crate) struct SharedState {
    pub(crate) app: WeftDesktopApp,
    dirty: bool,
    /// Where each pane's terminal was last painted, and its cell width, to
    /// find the cell under the pointer.
    pub(crate) grids: HashMap<(PathBuf, u32), (Point<Pixels>, f32)>,
    /// Where an app started after this one hands over its project.
    instance: Option<crate::instance::Listening>,
    /// The window is to come in front: another start asked for it.
    raise: bool,
    /// The panes whose terminal had output since the window last looked.
    output: Vec<(PathBuf, u32)>,
}

#[derive(Clone, Copy, PartialEq)]
struct InheritedText {
    color: Rgba,
    font_size: f32,
    font_weight: FontWeight,
    font_mono: bool,
    line_height: Option<f32>,
    nowrap: bool,
    ellipsis: bool,
    pre: bool,
    /// In a box that does something when clicked.
    clicked: bool,
}

struct GpuiDesktopView {
    shared: Arc<Mutex<SharedState>>,
    focus_handle: FocusHandle,
    wheel_accum: f32,
    /// The pane a drag is selecting in.
    selecting: Option<(PathBuf, u32)>,
    /// Where the focused text field was last painted.
    painted: Rc<RefCell<Painted>>,
    /// Each scroll that reads more above its top, and its first child's id.
    scrolls: RefCell<HashMap<String, (ScrollHandle, Option<String>)>>,
    /// The element tree last built from the app.
    last: Option<Element>,
    /// Each conversation's list, by its scroll's key: kept while the app
    /// runs, so each agent's conversation keeps its place.
    lists: RefCell<HashMap<String, Listed>>,
    /// Each scroll with something drawn over it away from its end: whether
    /// it was at its end when last drawn.
    drawn_at_end: RefCell<HashMap<String, bool>>,
    /// `last` was built when the view was told something changed, for the
    /// draw that follows.
    fresh: bool,
    /// The view was told something changed since it last drew.
    stale: bool,
    /// Only terminals were told to draw again, or a list scrolled, since the
    /// view last drew: its tree is as it was.
    output_only: bool,
    /// This draw builds the tree from the app again.
    rebuilding: Cell<bool>,
    /// Something reads the window by its names, as a screen reader does. Every
    /// part is then drawn on every draw: one drawn as it was says no names, and
    /// what it holds would be gone for the reader.
    read_aloud: Cell<bool>,
    /// A test has no screen reader to connect.
    #[cfg(test)]
    reader: bool,
    /// How many times the tree was built from the app, for a test.
    builds: usize,
    /// Each pane's terminal, a view of its own.
    terminals: RefCell<HashMap<(PathBuf, u32), ::gpui::Entity<TerminalView>>>,
    /// The boxes that hold no terminal, field or page and take their size
    /// from around them, each a view of its own, by their place in the tree.
    parts: RefCell<HashMap<String, ::gpui::Entity<Part>>>,
    /// The terminals and parts this build drew.
    kept: RefCell<Kept>,
    /// The file open in each pane that has one, by its viewer's id.
    #[cfg(target_os = "macos")]
    viewers: RefCell<HashMap<u64, ::gpui::Entity<crate::viewer::ViewerView>>>,
    /// The divider being dragged: where the pointer started, and the
    /// conversation's width then.
    resizing: Option<(f32, f32)>,
    /// A slider is held.
    sliding: bool,
    /// The words picked in a conversation, and the drag that picks them.
    picks: Picks,
    /// Counts the messages copied.
    copies: u64,
    /// The window is drawn on the light sheet.
    light: bool,
    /// The appearance the system was last told to draw its own parts in.
    #[cfg(target_os = "macos")]
    told: Option<weft_core::state::Appearance>,
}

/// A conversation's list: where it is scrolled and each block's height, the
/// blocks it holds, and the text style they inherit.
struct Listed {
    state: ListState,
    blocks: Rc<RefCell<Vec<Element>>>,
    text: Rc<Cell<InheritedText>>,
}

/// The terminals and parts one build drew; the rest are dropped.
#[derive(Default)]
struct Kept {
    terminals: HashSet<(PathBuf, u32)>,
    parts: HashSet<String>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    viewers: HashSet<u64>,
}

/// A box of the window that holds no terminal and whose size is set by the
/// boxes around it, not by what it holds. It is laid out and drawn again
/// only when the window was told something changed, so a terminal's output
/// leaves it as it was.
struct Part {
    desktop: WeakEntity<GpuiDesktopView>,
    /// The box, filling the place the window gives it.
    el: Element,
    text: InheritedText,
    path: String,
    /// How many times it was drawn, for a test.
    drawn: usize,
}

impl Render for Part {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        let Some(desktop) = self.desktop.upgrade() else { return gpui_div().into_any_element() };
        let (el, text, path) = (&self.el, self.text, &self.path);
        desktop.update(cx, |view, cx| {
            palette::set_light(view.light);
            view.build_gpui_element(el, text, false, path, None, cx)
        })
    }
}

impl Focusable for GpuiDesktopView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl GpuiDesktopView {
    /// The view over `shared`, with the keyboard.
    fn new(shared: Arc<Mutex<SharedState>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        // Told something changed: the tree is built again, and each part of
        // it whose boxes changed is drawn again with it, told before the
        // window draws: a long conversation is not laid out again each time
        // the bar's clock moves.
        cx.observe_self(|this: &mut Self, cx| {
            this.stale = true;
            let tree = this.built();
            let parts: Vec<_> =
                this.parts.borrow().iter().map(|(k, p)| (k.clone(), p.clone())).collect();
            for (path, part) in parts {
                match at_path(&tree, &path).map(filling) {
                    Some(el) if part.read(cx).el == el => {}
                    Some(el) => part.update(cx, |p, cx| {
                        p.el = el;
                        cx.notify();
                    }),
                    None => part.update(cx, |_, cx| cx.notify()),
                }
            }
            this.last = Some(tree);
            this.fresh = true;
        })
        .detach();
        GpuiDesktopView {
            shared,
            focus_handle,
            wheel_accum: 0.0,
            selecting: None,
            painted: Rc::default(),
            scrolls: RefCell::default(),
            last: None,
            lists: RefCell::default(),
            drawn_at_end: RefCell::default(),
            fresh: false,
            stale: true,
            output_only: false,
            rebuilding: Cell::new(true),
            read_aloud: Cell::new(false),
            #[cfg(test)]
            reader: false,
            builds: 0,
            terminals: RefCell::default(),
            parts: RefCell::default(),
            kept: RefCell::default(),
            #[cfg(target_os = "macos")]
            viewers: RefCell::default(),
            resizing: None,
            sliding: false,
            picks: Picks::new(cx),
            copies: 0,
            light: false,
            #[cfg(target_os = "macos")]
            told: None,
        }
    }

    /// The window's tree, built from the app.
    fn built(&self) -> Element {
        match self.shared.lock() {
            Ok(mut guard) => {
                // What the person says is seen, wherever they had scrolled to.
                if let Some((project, pane)) = guard.app.spoke.take() {
                    self.to_its_end(&project, pane);
                }
                let mut tree = guard.app.render();
                keep_whole_in_scrolls(&mut tree);
                tree
            }
            Err(_) => crate::gpui::div(),
        }
    }
}

/// A dragged tab, under the pointer: its status and name.
struct DragChip(TabDrag);

/// What a sign is called, under the pointer.
struct SignName(SharedString);

impl Render for SignName {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        gpui_div()
            .px(px(8.0))
            .py(px(4.0))
            .max_w(px(280.0))
            .rounded(px(4.0))
            .bg(parse_color(palette::SURFACE))
            .border_1()
            .border_color(parse_color(palette::LINE))
            .text_color(parse_color(palette::TEXT))
            .font_family(crate::fonts::SANS)
            .text_size(px(12.0))
            .child(self.0.clone())
    }
}

impl Render for DragChip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut chip = gpui_div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(parse_color(palette::SELECTED_BG))
            .border_1()
            .border_color(parse_color(palette::BLUE_BORDER))
            .text_color(parse_color(palette::BLUE_BORDER))
            .font_family(crate::fonts::SANS)
            .text_size(px(13.0));
        if let Some((glyph, colour)) = self.0.shape {
            chip = chip.child(
                gpui_div()
                    .font_family(crate::fonts::MONO)
                    .text_size(px(10.0))
                    .text_color(parse_color(colour))
                    .child(glyph),
            );
        }
        chip.child(self.0.label.clone())
    }
}

/// Every style the views may use. Each is drawn by [`style`]; a view that
/// uses another fails a test.
#[cfg(test)]
pub(crate) const STYLES: &[&str] = &[
    "align-items",
    "align-self",
    "animation",
    "background",
    "border",
    "border-bottom",
    "border-color",
    "border-left",
    "border-radius",
    "border-right",
    "border-top",
    "bottom",
    "color",
    "display",
    "flex",
    "flex-direction",
    "flex-shrink",
    "flex-wrap",
    "font-family",
    "font-size",
    "font-weight",
    "gap",
    "height",
    "inset",
    "justify-content",
    "left",
    "line-height",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "opacity",
    "overflow",
    "overflow-x",
    "overflow-y",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "position",
    "right",
    "text-align",
    "text-overflow",
    "top",
    "white-space",
    "width",
    "z-index",
];

/// Whether a scroll is at its end, or was never drawn: within a few pixels,
/// as a wheel leaves it.
pub(crate) fn at_end(handle: &ScrollHandle) -> bool {
    -handle.offset().y >= handle.max_offset().y - px(24.0)
}

/// What a scroll holds is never squeezed to fit it: each child of a column
/// that scrolls down, or of a row that scrolls across, keeps its size on that
/// axis, so it runs past the scroll's end and the scroll moves it. A child
/// clipped with `overflow: hidden` would otherwise shrink to fit and lose
/// its end.
fn keep_whole_in_scrolls(el: &mut Element) {
    let (x, y) = scroll_axes(&el.styles);
    let direction = el.styles.iter().find(|(k, _)| k == "flex-direction").map(|(_, v)| v.as_str());
    let keep = (y && direction == Some("column")) || (x && direction == Some("row"));
    for child in &mut el.children {
        if keep && !child.styles.iter().any(|(k, _)| k == "flex-shrink") {
            child.styles.push(("flex-shrink".into(), "0".into()));
        }
        keep_whole_in_scrolls(child);
    }
}

/// The axes an element scrolls on, `(x, y)`: its `overflow-x` and
/// `overflow-y` of `auto` or `scroll`.
fn scroll_axes(styles: &[(String, String)]) -> (bool, bool) {
    let scrolls =
        |axis: &str| styles.iter().any(|(k, v)| k == axis && (v == "auto" || v == "scroll"));
    (scrolls("overflow-x"), scrolls("overflow-y"))
}

/// The window's text input, for the field that has the keyboard: typing,
/// what an input method composes and commits, and where it puts its window.
impl EntityInputHandler for GpuiDesktopView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut guard = self.shared.lock().ok()?;
        let text = focused(&mut guard.app)?.text().to_string();
        let bytes = field_view::range_from_utf16(&text, &range);
        adjusted.replace(field_view::range_to_utf16(&text, &bytes));
        Some(text[bytes].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let mut guard = self.shared.lock().ok()?;
        let f = focused(&mut guard.app)?;
        Some(UTF16Selection {
            range: field_view::range_to_utf16(f.text(), &f.selection()),
            reversed: f.reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let mut guard = self.shared.lock().ok()?;
        let f = focused(&mut guard.app)?;
        f.marked.as_ref().map(|m| field_view::range_to_utf16(f.text(), m))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.shared.lock()
            && let Some(f) = focused(&mut guard.app)
        {
            f.marked = None;
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(mut guard) = self.shared.lock()
            && let Some(f) = focused(&mut guard.app)
        {
            let bytes = range.map(|r| field_view::range_from_utf16(f.text(), &r));
            match bytes {
                Some(r) => f.replace(Some(r), text, true),
                None if f.marked.is_some() => f.replace(None, text, false),
                None => f.type_text(text),
            }
            guard.app.typed();
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(mut guard) = self.shared.lock()
            && let Some(f) = focused(&mut guard.app)
        {
            let bytes = range.map(|r| field_view::range_from_utf16(f.text(), &r));
            let inside = selected.map(|r| field_view::range_from_utf16(text, &r));
            f.mark(bytes, text, inside);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let text = {
            let mut guard = self.shared.lock().ok()?;
            focused(&mut guard.app)?.text().to_string()
        };
        self.painted.borrow().bounds_for(field_view::range_from_utf16(&text, &range))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let ix = self.painted.borrow().index_for(at)?;
        let mut guard = self.shared.lock().ok()?;
        Some(field_view::to_utf16(focused(&mut guard.app)?.text(), ix))
    }
}

impl GpuiDesktopView {
    fn is_read_aloud(&self, window: &Window) -> bool {
        #[cfg(test)]
        if self.reader {
            return true;
        }
        window.is_a11y_active()
    }
}

impl Render for GpuiDesktopView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use weft_core::state::Appearance;
        self.make_ready(cx);
        let appearance =
            self.shared.lock().map(|g| g.app.state.settings.appearance).unwrap_or_default();
        // The title bar, menus and a file's page are the system's: told the
        // person's choice, they draw in it too.
        #[cfg(target_os = "macos")]
        if self.told != Some(appearance) {
            self.told = Some(appearance);
            crate::viewer::draw_system_parts(appearance);
        }
        let light = match appearance {
            Appearance::Light => true,
            Appearance::Dark => false,
            Appearance::System => matches!(
                window.appearance(),
                ::gpui::WindowAppearance::Light | ::gpui::WindowAppearance::VibrantLight
            ),
        };
        if light != self.light {
            self.light = light;
            self.parts.borrow_mut().clear();
            self.stale = true;
            if let Ok(mut guard) = self.shared.lock() {
                guard.app.light = light;
            }
        }
        palette::set_light(light);
        self.picks.drawing(cx);
        // Drawn for terminals' output alone, the tree and its parts are as
        // they were; told anything else, both are built again.
        let output_only = std::mem::take(&mut self.output_only);
        let rebuild = std::mem::take(&mut self.stale) || !output_only || self.last.is_none();
        if rebuild {
            if !std::mem::take(&mut self.fresh) {
                self.last = Some(self.built());
            }
            self.builds += 1;
            *self.kept.borrow_mut() = Default::default();
        }
        self.rebuilding.set(rebuild);
        self.read_aloud.set(self.is_read_aloud(window));
        let root_text = InheritedText {
            color: parse_color(palette::TEXT),
            font_size: 13.0,
            font_weight: FontWeight(400.0),
            font_mono: false,
            line_height: None,
            nowrap: false,
            ellipsis: false,
            pre: false,
            clicked: false,
        };
        let drawn = gpui_div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _window, cx| this.resize(e, cx)))
            // A click anywhere on Weft's own view takes the keyboard back
            // from a file's page, or from the window once a page is gone.
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _window, cx| {
                #[cfg(target_os = "macos")]
                crate::viewer::take_keys(_window);
                this.pressed_anywhere(e, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| {
                    this.resizing = None;
                    this.let_go(window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| this.let_go(window, cx)),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(parse_color(palette::CANVAS))
            .text_color(parse_color(palette::TEXT))
            .font_family(crate::fonts::SANS);
        let room = Room { width: true, height: true, flex: true, row: false };
        let root_el = self.last.as_ref().expect("built above");
        let root = self.build_gpui_element(root_el, root_text, false, "0", Some(room), cx);
        if rebuild {
            // What this build did not draw is gone.
            let kept = self.kept.borrow();
            self.terminals.borrow_mut().retain(|k, _| kept.terminals.contains(k));
            self.parts.borrow_mut().retain(|k, _| kept.parts.contains(k));
            // A file still open but not drawn keeps its page, out of sight;
            // a file closed takes its page with it.
            #[cfg(target_os = "macos")]
            if let Ok(guard) = self.shared.lock() {
                let files = &guard.app.files;
                let before = self.viewers.borrow().len();
                self.viewers.borrow_mut().retain(|id, view| {
                    let open = files.get(*id).is_some();
                    if open && !kept.viewers.contains(id) {
                        view.read(cx).hide();
                    }
                    open
                });
                // A page closed takes the keyboard with it, if it had it:
                // Weft's view takes it first.
                if self.viewers.borrow().len() < before {
                    crate::viewer::take_keys(window);
                }
            }
        }
        drawn.child(root).child(Self::follows_a_drag(cx))
    }
}

/// The files and pictures that were copied; none where words were. Files
/// copied bring their names as words too.
fn given(copied: &ClipboardItem) -> Vec<Given> {
    let all = copied.entries().iter().flat_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => {
            paths.paths().iter().cloned().map(Given::File).collect()
        }
        ClipboardEntry::Image(image) => match ending(image.format) {
            Some(ending) => vec![Given::Copied { bytes: image.bytes.clone(), ending }],
            None => vec![],
        },
        ClipboardEntry::String(_) => vec![],
    });
    let all: Vec<Given> = all.collect();
    let words = copied.entries().iter().any(|e| matches!(e, ClipboardEntry::String(_)));
    let files = all.iter().any(|g| matches!(g, Given::File(_)));
    if words && !files { vec![] } else { all }
}

fn ending(format: ::gpui::ImageFormat) -> Option<&'static str> {
    use ::gpui::ImageFormat as F;
    Some(match format {
        F::Png => "png",
        F::Jpeg => "jpg",
        F::Webp => "webp",
        F::Gif => "gif",
        F::Svg => "svg",
        F::Bmp => "bmp",
        F::Tiff => "tiff",
        F::Ico | F::Pnm => return None,
    })
}

/// A picture, at the size its styles give: the person's own, or one of
/// Weft's, drawn from its SVG.
fn picture(el: &Element) -> AnyElement {
    let named = |k: &str| el.attrs.iter().chain(&el.styles).find(|(n, _)| n == k).map(|(_, v)| v);
    let owned: String;
    let bytes: &[u8] = match (&el.photo, named("svg")) {
        (Some(photo), _) => photo,
        (None, Some(svg)) if palette::light() => {
            owned = palette::theme_svg(svg);
            owned.as_bytes()
        }
        (None, Some(svg)) => svg.as_bytes(),
        (None, None) => {
            let src = named("src").map(|n| {
                if n == "weft-banner" && palette::light() {
                    "weft-banner-light"
                } else {
                    n.as_str()
                }
            });
            match src.and_then(crate::gpui::asset) {
                Some(bytes) => bytes,
                None => return gpui_div().into_any_element(),
            }
        }
    };
    let form = match el.photo {
        Some(_) => ::gpui::ImageFormat::Png,
        None => ::gpui::ImageFormat::Svg,
    };
    let image = Arc::new(::gpui::Image::from_bytes(form, bytes.to_vec()));
    let mut picture = ::gpui::img(image).flex_none();
    if el.photo.is_some() {
        picture = picture.rounded(px(3.));
    }
    if let Some(w) = named("width").and_then(|v| parse_px(v)) {
        picture = picture.w(px(w));
    }
    if let Some(h) = named("height").and_then(|v| parse_px(v)) {
        picture = picture.h(px(h));
    }
    picture.into_any_element()
}

/// How long a bar of the wave takes to rise, and as long to fall.
const WAVE_MS: u64 = 1100;

/// How tall a bar of the wave stands, of its whole height, `at` so many of
/// those since it began.
fn wave(at: f32) -> f32 {
    const STEPS: [(f32, f32); 4] = [(0.0, 0.15), (0.35, 0.7), (0.6, 0.35), (1.0, 1.0)];
    let at = at.rem_euclid(2.0);
    let at = if at > 1.0 { 2.0 - at } else { at };
    let to = STEPS.iter().position(|(t, _)| at < *t).unwrap_or(STEPS.len() - 1).max(1);
    let ((t0, h0), (t1, h1)) = (STEPS[to - 1], STEPS[to]);
    let part = ((at - t0) / (t1 - t0)).clamp(0.0, 1.0);
    h0 + (h1 - h0) * part * part * (3.0 - 2.0 * part)
}

/// One of Weft's own pictures turning round its centre, as a spinner does:
/// drawn in the accent, from the asset source.
fn spinning(el: &Element, path: &str) -> AnyElement {
    let named = |k: &str| el.attrs.iter().chain(&el.styles).find(|(n, _)| n == k).map(|(_, v)| v);
    let Some(src) = named("src") else { return gpui_div().into_any_element() };
    let side = named("width").and_then(|v| parse_px(v)).unwrap_or(16.0);
    let turn = Animation::new(Duration::from_millis(2400)).repeat();
    ::gpui::svg()
        .path(SharedString::from(src.clone()))
        .size(px(side))
        .text_color(parse_color(palette::BLUE_BORDER))
        .with_animation(
            ElementId::Name(SharedString::from(format!("spin:{path}"))),
            turn,
            |s, t| s.with_transformation(::gpui::Transformation::rotate(::gpui::percentage(t))),
        )
        .into_any_element()
}

/// Weft's own pictures, for the elements that draw from a path.
struct Pictures;

impl ::gpui::AssetSource for Pictures {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(crate::gpui::asset(path).map(std::borrow::Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
