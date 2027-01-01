//! The window worked by its keys: what Tab reaches, what the arrows and Enter
//! do there, what Escape puts away, and where the keyboard goes after.

use weft_core::session::Runs;

use super::*;
use crate::action::{Action, BarAct, Menu, Notified, PaneAct, SessionAct, SheetAct, WindowAct};
use crate::keys::Shortcut;

/// Two clicks on one button closer than this are one.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(600);

/// What covers what, the front agent lowest: the keyboard stays in the top one.
const FRONT: u8 = 0;
const PAGE: u8 = 1;
const DIALOG: u8 = 2;
const MENU: u8 = 3;

/// What the keyboard can be on.
#[derive(Debug, Clone, PartialEq)]
enum Stop {
    Act(Action),
    Field(Focus),
}

/// What else the arrows move in.
const LISTS: &[&str] = &["request options", "answers", "eval items"];

/// What puts a dialog or a page away, changing nothing.
const AWAY: &[&str] =
    &["btn Cancel", "btn Close", "btn Back", "eval crumb", "sheet back", "start close"];

fn stops(el: &Element, out: &mut Vec<Stop>) {
    let own = el.action.clone().map(Stop::Act).or(el.field.map(Stop::Field));
    out.extend(own.filter(|s| !out.contains(s)));
    el.children.iter().for_each(|c| stops(c, out));
}

fn stops_in(el: &Element) -> Vec<Stop> {
    let mut out = Vec::new();
    stops(el, &mut out);
    out
}

/// The first of `layers` that is shown and does something.
fn first_of<'a>(el: &'a Element, layers: &[&str]) -> Option<&'a Action> {
    layers.iter().find_map(|l| el.find_layer(l)?.action.as_ref())
}

/// Moving to it in its list is picking it.
fn picks(a: &Action) -> bool {
    matches!(
        a,
        Action::Bar(BarAct::SealAnswer(_))
            | Action::Sheet(SheetAct::EvalOpen(_))
            | Action::Pane(PaneAct::Session { act: SessionAct::Choose { many: false, .. }, .. })
    )
}

/// The element that does `act` drawn as the one with the keyboard, its list
/// scrolled to it; whether it was found.
pub(super) fn mark(el: &mut Element, act: &Action) -> bool {
    if el.action.as_ref() == Some(act) {
        el.marked = true;
        return true;
    }
    let Some(at) = el.children.iter_mut().position(|c| mark(c, act)) else { return false };
    el.shows = el.shows.map(|_| at);
    true
}

impl WeftDesktopApp {
    fn level(&self) -> u8 {
        if self.dialogs.menu.is_some() {
            MENU
        } else if !self.bar_is_free() {
            DIALOG
        } else if self.places.page().is_some() {
            PAGE
        } else {
            FRONT
        }
    }

    /// What shows at the top, of the whole window's tree.
    fn top<'a>(&self, window: &'a Element) -> Vec<&'a Element> {
        let body = window.children.get(1);
        let page = body.and_then(|b| b.children.last());
        match self.level() {
            MENU => {
                let menu = self.dialogs.menu.as_ref().and_then(|m| window.find_layer(&m.layer()));
                menu.into_iter().collect()
            }
            DIALOG => {
                let seal = window.find_layer("Seal dialog");
                seal.or(window.children.get(2)).into_iter().collect()
            }
            PAGE => page.into_iter().collect(),
            _ => ["request", "session foot", "resume foot"]
                .iter()
                .filter_map(|l| page?.find_layer(l))
                .collect(),
        }
    }

    /// All the keyboard can be on there, in Tab's order: the Eval line comes
    /// after the message field, though it is drawn above it.
    fn reachable(&self, window: &Element) -> Vec<Stop> {
        let mut all: Vec<Stop> = Vec::new();
        self.top(window).into_iter().for_each(|el| stops(el, &mut all));
        let line = window.find_layer("eval line").map(stops_in).unwrap_or_default();
        if all.contains(&Stop::Field(Focus::Message)) {
            all.retain(|s| !line.contains(s));
            let field = all.iter().position(|s| *s == Stop::Field(Focus::Message));
            let after = field.map_or(0, |at| at + 1);
            all.splice(after..after, line);
        }
        all
    }

    fn at(&self) -> Option<Stop> {
        match self.typing.focus {
            Focus::Button => self.typing.marked.clone().map(Stop::Act),
            field => Some(Stop::Field(field)),
        }
    }

    fn go(&mut self, to: Stop) {
        match to {
            Stop::Act(a) => (self.typing.focus, self.typing.marked) = (Focus::Button, Some(a)),
            Stop::Field(f) => self.typing.focus = f,
        }
    }

    /// The terminal in front takes every key, unless something is over it.
    pub fn typing_in_terminal(&self) -> bool {
        let Some((project, pane)) = self.terminal_in_front() else { return false };
        let runs = self.client(&project).and_then(|c| c.agent(pane)).map(|s| s.runs);
        self.typing.focus == Focus::Terminal
            && self.level() < DIALOG
            && (self.signing_in().is_some()
                || !matches!(runs, Some(Runs::Ended | Runs::Closed | Runs::Untrusted)))
    }

    /// What Enter or Space does: the button the keyboard is on.
    pub fn pressed(&self, chord: &str) -> Option<Action> {
        let on = matches!(chord, "enter" | "space") && self.typing.focus == Focus::Button;
        self.typing.marked.clone().filter(|_| on)
    }

    /// Any other key for what the window shows; whether it was one.
    pub fn key(&mut self, chord: &str) -> bool {
        if self.typing_in_terminal() {
            return false;
        }
        match chord {
            "tab" | "shift-tab" => self.step(chord == "tab"),
            "up" | "down" => self.arrow(chord == "down"),
            "escape" => self.put_away(),
            _ => false,
        }
    }

    /// One of the window's shortcuts for the agent in front.
    pub fn shortcut(&mut self, shortcut: Shortcut) {
        let window = self.render();
        let does = |wanted: fn(&SessionAct) -> bool| {
            stops_in(&window).into_iter().find_map(|s| match s {
                Stop::Act(Action::Pane(PaneAct::Session { project, pane, act }))
                    if wanted(&act) =>
                {
                    Some(Action::from(PaneAct::Session { project, pane, act }))
                }
                _ => None,
            })
        };
        match shortcut {
            _ if self.level() >= DIALOG => {}
            Shortcut::Eval => {
                let button = does(|a| matches!(a, SessionAct::Eval | SessionAct::StopEval(_)));
                if let Some(button) = button {
                    self.go(Stop::Act(button.clone()));
                    self.dispatch(button);
                }
            }
            Shortcut::Terminal => {
                if let Some(open) = does(|a| matches!(a, SessionAct::Terminal)) {
                    self.dispatch(open);
                }
            }
            Shortcut::NextWaiting => self.next_waiting(),
            _ => {}
        }
    }

    /// To what the agent in front asks, or, with the keyboard there already,
    /// to what waits next for the person: on its first answer.
    fn next_waiting(&mut self) {
        let asks = |n: &crate::notices::Notice| {
            n.state == weft_core::notice::State::Asks && n.about != Notified::Device
        };
        let waiting: Vec<_> = self.notices().into_iter().filter(asks).map(|n| n.about).collect();
        let front = self.front().map(|(project, pane)| Notified::Agent { project, pane });
        let here = waiting.iter().position(|w| Some(w) == front.as_ref());
        let asked = self.render().find_layer("request").map(stops_in).unwrap_or_default();
        let on = self.at().is_some_and(|at| asked.contains(&at));
        let next = here.map_or(0, |at| at + usize::from(on));
        let Some(next) = waiting.get(next).or(waiting.first()) else { return };
        self.dispatch(WindowAct::OpenNotice(next.clone()));
        let window = self.render();
        let first = window.find_layer("request").map(stops_in).unwrap_or_default();
        if let Some(first) = first.into_iter().next() {
            self.go(first);
        }
    }

    /// Whether a click on `action` repeats the one just made: a double
    /// click does what one click does, once.
    pub fn clicked_again(&mut self, action: &crate::action::Action) -> bool {
        let now = std::time::Instant::now();
        let again = self.acts.last_click.as_ref().is_some_and(|(last, at)| {
            last == action && now.saturating_duration_since(*at) < DOUBLE_CLICK
        });
        self.acts.last_click = Some((action.clone(), now));
        again
    }

    /// A click: the keyboard leaves the button it was on.
    pub fn clicked(&mut self) {
        if self.typing.focus == Focus::Button {
            self.typing.focus = self.rest();
        }
    }

    fn step(&mut self, on: bool) -> bool {
        let all = self.reachable(&self.render());
        if all.is_empty() {
            return false;
        }
        let at = self.at().and_then(|now| all.iter().position(|s| *s == now));
        let to = match (at, on) {
            (Some(at), true) => (at + 1) % all.len(),
            (Some(at), false) => (at + all.len() - 1) % all.len(),
            (None, true) => 0,
            (None, false) => all.len() - 1,
        };
        self.go(all[to].clone());
        true
    }

    /// Up or down in the list the keyboard is in, or in the Eval's items,
    /// which need no more than an empty message field.
    fn arrow(&mut self, down: bool) -> bool {
        let window = self.render();
        let now = self.at();
        let menu = self.dialogs.menu.as_ref().map(Menu::layer);
        let lists = self.top(&window).into_iter().flat_map(|top| {
            menu.iter()
                .map(String::as_str)
                .chain(LISTS.iter().copied())
                .filter_map(|l| top.find_layer(l))
                .collect::<Vec<_>>()
        });
        let free = self.level() == MENU
            || (self.typing.focus == Focus::Message && self.message_text().is_empty());
        for list in lists {
            let name = list.layer_name.as_deref();
            let mut rows = stops_in(list);
            let items = name == Some("eval items");
            if items {
                rows.retain(|s| matches!(s, Stop::Act(Action::Sheet(SheetAct::EvalOpen(_)))));
            }
            let inside = now.as_ref().is_some_and(|n| rows.contains(n));
            if rows.is_empty() || !(inside || (free && (items || self.level() == MENU))) {
                continue;
            }
            let shown = items.then(|| picked_item(list)).flatten().map(Stop::Act);
            let at = rows.iter().position(|s| Some(s) == shown.as_ref().or(now.as_ref()));
            let to = match (at, down) {
                (None, _) => 0,
                (Some(at), true) => (at + 1).min(rows.len() - 1),
                (Some(at), false) => at.saturating_sub(1),
            };
            let to = rows[to].clone();
            if inside || !items {
                self.go(to.clone());
            }
            if let Stop::Act(act) = to
                && picks(&act)
            {
                self.dispatch(act);
            }
            return true;
        }
        false
    }

    /// Escape in a field of the window's: in the message, a step picked for it
    /// is taken off first. Else the keyboard leaves the field.
    pub(crate) fn leave_field(&mut self, which: Focus) {
        if which == Focus::Message
            && let Some((project, pane)) = self.front()
            && self.step_of(&project, pane).is_some()
        {
            return self.set_step(&project, pane, None);
        }
        self.typing.focus = Focus::Terminal;
        self.settle();
    }

    fn put_away(&mut self) -> bool {
        // A field of a dialog or a page is left first; the message stays with
        // the Eval it is under.
        let on_field =
            !matches!(self.typing.focus, Focus::Button | Focus::Terminal | Focus::Message);
        let level = self.level();
        if level == MENU {
            self.dispatch(WindowAct::ClosePopovers);
            return true;
        }
        if on_field {
            return false;
        }
        if level == PAGE {
            self.dispatch(SheetAct::Back);
            return true;
        }
        if level == DIALOG {
            let window = self.render();
            let away = self.top(&window).into_iter().find_map(|el| first_of(el, AWAY));
            if let Some(away) = away.cloned() {
                self.dispatch(away);
                return true;
            }
        }
        if self.typing.focus == Focus::Button {
            self.typing.focus = self.rest();
            return true;
        }
        false
    }

    /// Whether the button the keyboard is on is still there to press.
    pub(super) fn button_shows(&self) -> bool {
        self.typing.marked.as_ref().is_some_and(|act| self.drawn().find_action(act).is_some())
    }

    /// Where the keyboard is before an act.
    pub(super) fn keyboard(&self) -> (u8, Option<Action>) {
        (self.level(), self.typing.marked.clone().filter(|_| self.typing.focus == Focus::Button))
    }

    /// The keyboard after an act that was made with it at `was`: in a dialog
    /// it opened, on what changes nothing; in a menu a key opened, on what is
    /// picked there; and back on what opened one it closed.
    pub(super) fn keyboard_follows(&mut self, (was, on): (u8, Option<Action>)) {
        let now = self.level();
        let by_key = on.is_some();
        if now > was {
            self.dialogs.openers.push((was, on));
        }
        let mut back = None;
        while let Some((level, opener)) = self.dialogs.openers.pop_if(|(level, _)| *level >= now) {
            back = opener.filter(|_| level == now);
        }
        if let Some(opener) = back {
            return self.go(Stop::Act(opener));
        }
        if now == MENU && was != MENU && by_key {
            let window = self.drawn();
            let Some(menu) = self.top(&window).into_iter().next() else { return };
            let picked = in_view(menu).cloned();
            if let Some(to) = picked.map(Stop::Act).or_else(|| stops_in(menu).into_iter().next()) {
                self.go(to);
            }
        }
        let resting = matches!(self.typing.focus, Focus::Button | Focus::Terminal | Focus::Message);
        if now == DIALOG && was != DIALOG && resting {
            let window = self.render();
            let away = self.top(&window).into_iter().find_map(|el| first_of(el, AWAY).cloned());
            if let Some(away) = away {
                self.go(Stop::Act(away));
            }
        }
    }
}

/// What a menu's list keeps in view does.
fn in_view(menu: &Element) -> Option<&Action> {
    let own = menu.shows.and_then(|at| menu.children.get(at)?.action.as_ref());
    own.or_else(|| menu.children.iter().find_map(in_view))
}

/// The Eval's item that shows.
fn picked_item(list: &Element) -> Option<Action> {
    let picked = |l: &str| l.starts_with("eval item ") && l.ends_with(" picked");
    if list.layer_name.as_deref().is_some_and(picked) {
        return list.action.clone();
    }
    list.children.iter().find_map(picked_item)
}
