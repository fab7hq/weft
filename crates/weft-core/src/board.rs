//! What every client is told of a pane.

/// A pane, as everything outside the daemon sees one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneInfo {
    pub pane: u32,
    pub harness: String,
    pub running: bool,
    /// Started in turbo mode: its harness's turbo flags were added.
    pub turbo: bool,
    /// The Eval it judges, for a judge Weft started: listed under that Eval,
    /// never as an agent.
    pub judge: Option<String>,
}
