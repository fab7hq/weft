//! What every client is told of a pane.

/// A pane, as everything outside the daemon sees one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneInfo {
    pub pane: u32,
    pub harness: String,
    /// The command line this pane was started with, so a client knows whether
    /// a session is already open somewhere rather than starting it twice.
    pub spec: String,
    pub running: bool,
    /// Started in turbo mode: its harness's turbo flags were added.
    pub turbo: bool,
    /// The Eval it judges, for a judge Weft started: listed under that Eval,
    /// never as an agent.
    pub judge: Option<String>,
}
