//! An agent's pane as the daemon last said it, and its terminal.

use super::*;

/// One agent, as `weft-desktop` sees it, with its app's own terminal while
/// that is open; or the app's own login.
pub struct PaneView {
    /// What weftd last told of it; none for the app's own login.
    pub session: Option<Session>,
    /// What its agent took that its conversation does not show yet.
    pub landed: Vec<Message>,
    pub id: u32,
    pub harness: String,
    pub running: bool,
    /// The Eval it judges, for a judge pane: shown under that Eval.
    pub judge: Option<String>,
    pub turn: Option<Turn>,
    pub(super) term: weft_term::Term,
    /// The number of the last chunk the terminal holds: a chunk numbered no
    /// higher is already on the screen the daemon gave.
    pub(super) seq: u64,
    /// The rows the window paints, each brought up to date only when the
    /// terminal says it changed.
    pub(super) screen: Vec<Vec<weft_term::Cell>>,
}

impl PaneView {
    pub fn new(id: u32, harness: String) -> Self {
        let mut v = Self {
            session: None,
            landed: Vec::new(),
            id,
            harness,
            running: true,
            judge: None,
            turn: None,
            term: Self::terminal(24, 80),
            seq: 0,
            screen: Vec::new(),
        };
        v.repaint();
        v
    }

    /// It as weftd tells it now.
    pub(super) fn tell(&mut self, s: Session) {
        let was = self.session.take();
        let in_terminal = |s: &Session| s.runs == Runs::Terminal;
        // Its app's terminal is a new one each time it opens.
        if in_terminal(&s) && !was.as_ref().is_some_and(in_terminal) {
            let (rows, cols) = self.term.size();
            (self.term, self.seq) = (Self::terminal(rows, cols), 0);
            self.repaint();
        }
        for m in was.iter().flat_map(|was| &was.sending) {
            let still = s.sending.iter().chain(&s.inbox).any(|now| now.id == m.id);
            if !still && s.here() {
                self.landed.push(m.clone());
            }
        }
        self.harness.clone_from(&s.harness);
        (self.running, self.turn, self.judge) = (s.here(), s.turn_now(), s.judge.clone());
        self.session = Some(s);
    }

    /// The daemon answers what a harness asks about its terminal; this copy
    /// of it never does.
    pub(super) fn terminal(rows: u16, cols: u16) -> weft_term::Term {
        weft_term::Term::new(rows, cols, 10_000, |_| {})
    }

    /// Bring the rows the window paints up to date with the terminal.
    pub(super) fn repaint(&mut self) {
        match self.term.changed_rows() {
            None => self.screen = self.term.cells(),
            Some(rows) => {
                for r in rows {
                    if let Some(row) = self.screen.get_mut(r as usize) {
                        *row = self.term.row(r);
                    }
                }
            }
        }
    }

    /// Start from the screen the daemon gave when the project was opened.
    pub fn show(&mut self, screen: &weft_proto::OpenScreen) {
        self.term = Self::terminal(screen.rows, screen.cols);
        self.term.feed(&screen.bytes);
        self.seq = screen.seq;
        self.repaint();
    }

    /// A chunk the pane printed, unless the screen already holds it.
    pub fn output(&mut self, seq: u64, bytes: &[u8]) {
        if seq > self.seq {
            self.seq = seq;
            self.feed(bytes);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.term.feed(bytes);
        self.repaint();
    }

    pub fn contents(&self) -> String {
        self.term.contents()
    }

    /// The rows on view, a cell per column, as last brought up to date.
    pub fn screen(&self) -> &[Vec<weft_term::Cell>] {
        &self.screen
    }

    pub fn cursor(&self) -> (u16, u16) {
        self.term.cursor()
    }

    pub fn cursor_visible(&self) -> bool {
        self.term.cursor_visible()
    }

    pub fn modes(&self) -> weft_term::Modes {
        self.term.modes()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.bracketed_paste()
    }

    pub fn select_from(&mut self, at: (u16, u16)) {
        self.term.select_from(at);
        self.repaint();
    }

    pub fn select_to(&mut self, at: (u16, u16)) {
        self.term.select_to(at);
        self.repaint();
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_text()
    }

    pub fn scroll(&mut self, delta: i32) {
        self.term.scroll(delta);
        self.repaint();
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_to_bottom();
        self.repaint();
    }

    pub fn size(&self) -> (u16, u16) {
        self.term.size()
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        if (rows, cols) != self.term.size() {
            self.term.resize(rows, cols);
            self.repaint();
        }
    }

    pub fn info(&self) -> PaneInfo {
        PaneInfo {
            pane: self.id,
            harness: self.harness.clone(),
            running: self.running,
            turbo: false,
            judge: self.judge.clone(),
        }
    }
}
