//! The signs buttons carry, each drawn in the ink it is given.

use crate::gpui::{Element, svg_el};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Add,
    Close,
    Edit,
    File,
    Copy,
    Check,
    Bin,
    Running,
    Terminal,
    Layout,
    Side,
    Settings,
    Stop,
    Undo,
    Agent,
    Team,
    Eval,
    Remote,
    Project,
    Update,
    Mic,
}

impl Icon {
    /// The side of the box it is drawn in, and what is drawn.
    fn drawn(self) -> (u32, &'static str) {
        let path = match self {
            Icon::Play => r#"<path d="M5 3.5v9l7-4.5z" fill="INK"/>"#,
            Icon::Add => r#"<path d="M8 3v10M3 8h10"/>"#,
            Icon::Close => r#"<path d="M4 4l8 8M12 4l-8 8"/>"#,
            Icon::Edit => {
                r#"<path d="M3 13l.7-2.9L10.6 3.2a1.2 1.2 0 0 1 1.7 0l.5.5a1.2 1.2 0 0 1 0 1.7L5.9 12.3z"/>"#
            }
            Icon::File => r#"<path d="M4 1.5h5l3 3v10H4zM9 1.5v3h3"/>"#,
            Icon::Copy => {
                r#"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5"/>"#
            }
            Icon::Check => r#"<path d="M3 8.5l3.5 3.5L13 4.5"/>"#,
            Icon::Bin => r#"<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5"/>"#,
            Icon::Running => {
                return (
                    18,
                    r#"<circle cx="9" cy="9" r="7.5"/><rect x="6" y="6" width="6" height="6" rx="1" fill="INK" stroke="none"/>"#,
                );
            }
            Icon::Terminal => {
                r#"<rect x="1.5" y="2.5" width="13" height="11" rx="2"/><path d="M4.5 6l2 2-2 2M8.5 10.5h3"/>"#
            }
            Icon::Side => {
                r#"<rect x="1.5" y="2.5" width="13" height="11" rx="2"/><path d="M10 2.5v11"/>"#
            }
            Icon::Settings => {
                r#"<path d="M2.5 5h6M11.5 5h2M2.5 11h2M7.5 11h6"/><circle cx="10" cy="5" r="1.5"/><circle cx="6" cy="11" r="1.5"/>"#
            }
            Icon::Stop => r#"<rect x="4" y="4" width="8" height="8" rx="1" fill="INK"/>"#,
            Icon::Undo => r#"<path d="M5.5 3L3 5.5 5.5 8M3.2 5.5H10a3.2 3.2 0 0 1 0 6.5H6"/>"#,
            Icon::Agent => r#"<path d="M2.5 3.5h11v7.5H7l-3 2.5V11H2.5z"/>"#,
            Icon::Team => {
                r#"<circle cx="8" cy="3.8" r="1.8"/><circle cx="3.6" cy="12" r="1.8"/><circle cx="12.4" cy="12" r="1.8"/><path d="M7.1 5.4l-2.6 5M8.9 5.4l2.6 5"/>"#
            }
            Icon::Eval => r#"<circle cx="7" cy="7" r="4.5"/><path d="M10.3 10.3l3.2 3.2"/>"#,
            Icon::Remote => {
                r#"<path d="M2.5 6.5a8 8 0 0 1 11 0M4.7 9a4.8 4.8 0 0 1 6.6 0"/><circle cx="8" cy="11.8" r=".8" fill="INK"/>"#
            }
            Icon::Project => r#"<path d="M2 4h4.5l1.3 1.7H14v7H2z"/>"#,
            Icon::Mic => {
                r#"<rect x="6" y="1.5" width="4" height="8" rx="2"/><path d="M3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2.5"/>"#
            }
            Icon::Update => r#"<path d="M8 10.5V3M5 5.8l3-3 3 3M3 13h10"/>"#,
            Icon::Layout => {
                r#"<rect x="1.5" y="1.5" width="13" height="13" rx="2"/><path d="M8 1.5v13M1.5 8h13"/>"#
            }
        };
        (16, path)
    }
}

pub fn icon(which: Icon, ink: &str) -> Element {
    let (side, drawn) = which.drawn();
    let head = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}" viewBox="0 0 {side} {side}" fill="none" stroke="{ink}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">"#
    );
    svg_el(format!("{head}{}</svg>", drawn.replace("INK", ink))).w(side).h(side).shrink_0()
}
