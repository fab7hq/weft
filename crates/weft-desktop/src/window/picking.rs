//! A conversation's words picked with the pointer: where each piece was
//! painted, the drag over them, and the words to the clipboard.

use ::gpui::{
    Element as Drawn, GlobalElementId, HighlightStyle, InspectorElementId, LayoutId, StyledText,
    TextLayout,
};

use super::*;
use crate::picked::{Picked, Place, Unit};

/// How far the pointer goes, pressed, before it drags.
const DRAGS: f32 = 3.0;
/// How often a drag held past the conversation's edge scrolls it, and the
/// most it goes at once.
const ROLLS: Duration = Duration::from_millis(30);
const ROLLS_BY: f32 = 40.0;

/// One piece of a conversation's words as it was last painted.
pub(super) struct Piece {
    block: usize,
    way: Vec<usize>,
    /// Where its text starts in the words of its element.
    from: usize,
    text: SharedString,
    layout: TextLayout,
}

impl Piece {
    /// The byte of its element's words under `at`: the character's own, or the
    /// nearer of its two edges.
    fn at(&self, at: Point<Pixels>, nearer: bool) -> usize {
        let ix = match self.layout.index_for_position(at) {
            Ok(ix) => ix,
            Err(ix) => ix,
        };
        // Cut short, what is past its mark is the rest of it.
        let cut = self.layout.len() != self.text.len() || !self.layout.text().eq(&*self.text);
        if cut && ix + '…'.len_utf8() >= self.layout.len() {
            return self.from + self.text.len();
        }
        let ix = ix.min(self.text.len());
        let next = self.text.get(ix..).and_then(|t| t.chars().next()).map(|c| ix + c.len_utf8());
        if nearer
            && let Some(next) = next
            && let (Some(a), Some(b)) =
                (self.layout.position_for_index(ix), self.layout.position_for_index(next))
            && a.y == b.y
            && at.x - a.x > b.x - at.x
        {
            return self.from + next;
        }
        self.from + ix
    }
}

/// The pieces a conversation painted, the first drawn first.
type Pieces = Rc<RefCell<Vec<Piece>>>;

/// The block of a conversation being built.
pub(super) struct Saying {
    block: usize,
    /// The path of its element.
    base: String,
    pieces: Pieces,
    picked: Option<Picked>,
    /// What its row is called, for what shows while the pointer is on it.
    pub(super) row: SharedString,
}

/// The pointer pressed in a conversation.
pub(super) struct Picking {
    key: String,
    from: Point<Pixels>,
    at: Point<Pixels>,
    moved: bool,
    /// It scrolls by itself, the pointer past its edge.
    rolling: bool,
    /// What the press does if it picks nothing.
    does: Option<Action>,
}

/// What the window keeps of picking.
pub(super) struct Picks {
    /// What is picked, and in which conversation.
    pub(super) picked: RefCell<Option<(String, Picked)>>,
    pub(super) picking: Option<Picking>,
    /// What the element just pressed does as the pointer is let go.
    pub(super) pressed: Option<Action>,
    pub(super) saying: RefCell<Option<Saying>>,
    /// Each conversation this draw shows, and its pieces.
    pieces: RefCell<HashMap<String, Pieces>>,
    /// Told when only what is picked changed: the window draws again, its
    /// tree and its parts as they were.
    moved: ::gpui::Entity<()>,
}

impl Picks {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            picked: RefCell::default(),
            picking: None,
            pressed: None,
            saying: RefCell::default(),
            pieces: RefCell::default(),
            moved: cx.new(|_| ()),
        }
    }

    /// A draw of the window begins.
    pub(super) fn drawing(&self, cx: &App) {
        self.moved.read(cx);
        self.pieces.borrow_mut().clear();
    }

    /// A conversation is drawn, with nothing of it painted yet.
    pub(super) fn draws(&self, key: &str) -> Pieces {
        Rc::clone(self.pieces.borrow_mut().entry(key.to_string()).or_default())
    }

    /// The block at `block` is built from here until `built`.
    pub(super) fn builds(&self, key: &str, block: usize, base: &str, pieces: &Pieces) {
        let picked = self.picked.borrow().as_ref().filter(|(k, _)| k == key).map(|p| p.1.clone());
        *self.saying.borrow_mut() = Some(Saying {
            block,
            base: base.to_string(),
            pieces: Rc::clone(pieces),
            picked,
            row: SharedString::from(format!("{key} {block}")),
        });
    }

    pub(super) fn built(&self) {
        *self.saying.borrow_mut() = None;
    }

    /// Words of the element at `path`, `from` bytes into them: what is picked
    /// of them marked, and where they are painted noted.
    pub(super) fn words(
        &self,
        text: &str,
        whole: &str,
        from: usize,
        path: &str,
        styles: Vec<(Range<usize>, HighlightStyle)>,
    ) -> Words {
        let shown = if text.is_empty() { " " } else { text };
        let mut words =
            Words { text: StyledText::new(shown.to_string()), piece: None, pieces: Rc::default() };
        let mut picked = 0..0;
        if let Some(saying) = &*self.saying.borrow()
            && let Some(rest) = path.strip_prefix(saying.base.as_str())
        {
            let way: Vec<usize> = rest.split('/').filter_map(|i| i.parse().ok()).collect();
            if let Some(p) = &saying.picked {
                let taken = p.within(saying.block, &way, whole);
                let within = |at: usize| at.clamp(from, from + text.len()) - from;
                picked = within(taken.start)..within(taken.end);
            }
            words.pieces = Rc::clone(&saying.pieces);
            words.piece = Some(Piece {
                block: saying.block,
                way,
                from,
                text: SharedString::from(text.to_string()),
                layout: words.text.layout().clone(),
            });
        }
        let mark = HighlightStyle {
            background_color: Some(parse_color(palette::PICKED).into()),
            color: palette::light().then(::gpui::white),
            ..Default::default()
        };
        let marked = (!picked.is_empty()).then_some((picked, mark));
        words.text = words.text.with_highlights(::gpui::combine_highlights(styles, marked));
        words
    }
}

/// Words of a conversation, which note where they are painted.
pub(super) struct Words {
    text: StyledText,
    piece: Option<Piece>,
    pieces: Pieces,
}

impl Words {
    pub(super) fn mono(mut self, ranges: Vec<(Range<usize>, SharedString)>) -> Self {
        self.text = self.text.with_font_family_overrides(ranges);
        self
    }
}

impl IntoElement for Words {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Drawn for Words {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspected: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.text.request_layout(id, inspected, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspected: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspected, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspected: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut (),
        ready: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.paint(id, inspected, bounds, laid, ready, window, cx);
        self.pieces.borrow_mut().extend(self.piece.take());
    }
}

impl GpuiDesktopView {
    /// Draw what is picked, and only that, again.
    fn draw_picked(&mut self, cx: &mut Context<Self>) {
        self.output_only = true;
        self.picks.moved.update(cx, |_, cx| cx.notify());
    }

    /// The place in a conversation nearest to `at`.
    fn place_at(&self, key: &str, at: Point<Pixels>, nearer: bool) -> Option<Place> {
        let view = self.lists.borrow().get(key)?.state.viewport_bounds();
        let at = point(at.x, at.y.clamp(view.top(), view.bottom() - px(1.0)));
        let pieces = Rc::clone(self.picks.pieces.borrow().get(key)?);
        let pieces = pieces.borrow();
        let beside = |p: &&Piece| {
            let b = p.layout.bounds();
            b.top() <= at.y && at.y < b.bottom()
        };
        let far = |p: &Piece| {
            let b = p.layout.bounds();
            f32::from((b.left() - at.x).max(at.x - b.right()).max(px(0.0)))
        };
        let place = |p: &Piece, at: usize| Place { block: p.block, way: p.way.clone(), at };
        if let Some(p) = pieces.iter().filter(beside).min_by(|a, b| far(a).total_cmp(&far(b))) {
            return Some(place(p, p.at(at, nearer)));
        }
        // Between two lines, it is the end of the one above.
        let above = pieces.iter().filter(|p| p.layout.bounds().bottom() <= at.y);
        let last = above.max_by(|a, b| {
            let end = |p: &Piece| {
                let b = p.layout.bounds();
                (f32::from(b.bottom()), f32::from(b.right()))
            };
            end(a).partial_cmp(&end(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        match last {
            Some(p) => Some(place(p, p.from + p.text.len())),
            None => pieces.first().map(|p| place(p, p.from)),
        }
    }

    /// The pointer in a conversation: a drag picks its words, two presses a
    /// word, three a paragraph, and one with Shift goes on from what is picked.
    pub(super) fn conversation_pointer(&self, d: Div, key: String, cx: &mut Context<Self>) -> Div {
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _window, cx| {
                let does = this.picks.pressed.take();
                let unit = Unit::of(e.click_count);
                let Some(place) = this.place_at(&key, e.position, unit == Unit::Character) else {
                    return;
                };
                let was = this.picks.picked.take().filter(|(k, _)| *k == key);
                let picked = {
                    let lists = this.lists.borrow();
                    let Some(listed) = lists.get(&key) else { return };
                    let blocks = listed.blocks.borrow();
                    match was.filter(|_| e.modifiers.shift) {
                        Some((_, mut picked)) => {
                            picked.reach(&place, &blocks);
                            picked
                        }
                        None => Picked::new(unit, &place, &blocks),
                    }
                };
                this.picks.picking = Some(Picking {
                    key: key.clone(),
                    from: e.position,
                    at: e.position,
                    moved: false,
                    rolling: false,
                    does: does.filter(|_| picked.is_empty()),
                });
                if !picked.is_empty() {
                    this.draw_picked(cx);
                }
                this.picks.picked.replace(Some((key.clone(), picked)));
            }),
        )
    }

    /// A press anywhere puts away what is picked, but one that goes on from it.
    pub(super) fn pressed_anywhere(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        self.picks.pressed = None;
        let inside = |key: &str| {
            let lists = self.lists.borrow();
            lists.get(key).is_some_and(|l| l.state.viewport_bounds().contains(&e.position))
        };
        let goes_on = e.modifiers.shift
            && self.picks.picked.borrow().as_ref().is_some_and(|(key, _)| inside(key));
        if e.button == MouseButton::Left && !goes_on {
            self.unpick(cx);
        }
    }

    /// Nothing is picked any more.
    pub(super) fn unpick(&mut self, cx: &mut Context<Self>) {
        if self.picks.picked.take().is_some_and(|(_, p)| !p.is_empty()) {
            self.draw_picked(cx);
        }
    }

    /// The pointer moved, pressed in a conversation or not.
    pub(super) fn pick_to(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(picking) = &mut self.picks.picking else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.picks.picking = None;
            return;
        }
        picking.at = e.position;
        let gone = e.position - picking.from;
        if !picking.moved && f32::from(gone.x).hypot(f32::from(gone.y)) < DRAGS {
            return;
        }
        picking.moved = true;
        self.reach(cx);
        self.roll(cx);
    }

    /// Hears the pointer wherever it goes, past the window's edge too, where
    /// no box is under it.
    pub(super) fn follows_a_drag(cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        ::gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _window, cx| {
                    if phase == ::gpui::DispatchPhase::Bubble {
                        let _ = view.update(cx, |this, cx| this.pick_to(e, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// What is picked goes as far as the pointer.
    fn reach(&mut self, cx: &mut Context<Self>) {
        let Some(Picking { key, at, .. }) = &self.picks.picking else { return };
        let Some(place) = self.place_at(key, *at, true) else { return };
        let changed = {
            let lists = self.lists.borrow();
            let Some(listed) = lists.get(key) else { return };
            let mut picked = self.picks.picked.borrow_mut();
            let Some((_, picked)) = picked.as_mut() else { return };
            let was = picked.clone();
            picked.reach(&place, &listed.blocks.borrow());
            was != *picked
        };
        if changed {
            self.draw_picked(cx);
        }
    }

    /// How far past the conversation's top or bottom a drag is held.
    fn past(&self) -> Option<f32> {
        let Picking { key, at, moved, .. } = self.picks.picking.as_ref()?;
        let view = self.lists.borrow().get(key)?.state.viewport_bounds();
        let past = if at.y < view.top() {
            f32::from(at.y - view.top())
        } else {
            f32::from(at.y - view.bottom()).max(0.0)
        };
        (*moved && past != 0.0).then_some(past.clamp(-ROLLS_BY, ROLLS_BY))
    }

    /// A drag held past the edge scrolls the conversation until it comes back
    /// in or is let go.
    fn roll(&mut self, cx: &mut Context<Self>) {
        if self.past().is_none() {
            return;
        }
        let Some(picking) = &mut self.picks.picking else { return };
        if std::mem::replace(&mut picking.rolling, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ROLLS).await;
                let goes_on = this.update(cx, |this, cx| {
                    let past = this.past();
                    let Some(picking) = &mut this.picks.picking else { return false };
                    picking.rolling = past.is_some();
                    let Some(past) = past else { return false };
                    if let Some(listed) = this.lists.borrow().get(&picking.key) {
                        let list = &listed.state;
                        // At its end, its top is told as past its last block.
                        let at_end = list.logical_scroll_top().item_ix >= list.item_count();
                        let above =
                            if at_end { list.viewport_bounds().size.height } else { px(0.0) };
                        if past < 0.0 || !at_end {
                            list.scroll_by(px(past) - above);
                        }
                    }
                    this.reach(cx);
                    this.draw_picked(cx);
                    true
                });
                if !matches!(goes_on, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// The pointer let go: a press that picked nothing does what it was on.
    pub(super) fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picking) = self.picks.picking.take() else { return };
        if picking.moved {
            // What shows under the pointer shows again.
            self.draw_picked(cx);
        } else if let Some(action) = picking.does {
            self.click(action, window, cx);
        }
    }

    /// A click on what does `action`: two close together are one.
    pub(super) fn click(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let again = self.shared.lock().is_ok_and(|mut guard| {
            guard.app.clicked();
            guard.app.clicked_again(&action)
        });
        if !again {
            self.dispatch_action(action, window, cx);
        }
    }

    /// The words picked in a conversation that shows.
    pub(super) fn picked_words(&self) -> Option<String> {
        let picked = self.picks.picked.borrow();
        let (key, picked) = picked.as_ref().filter(|(_, p)| !p.is_empty())?;
        self.picks.pieces.borrow().get(key)?;
        let lists = self.lists.borrow();
        let blocks = lists.get(key)?.blocks.borrow();
        Some(picked.words(&blocks)).filter(|w| !w.is_empty())
    }
}
