//! Beside a pane making or changing a team (cards 20.5, 20.6, 20.9): the
//! team's rows as its folder reads so far, what a change touched in the
//! accent, or its test round live; its files that differ from when the pane
//! opened, each opened in the viewer; Test and Save, once the daemon says
//! its folder reads.

use std::path::Path;

use weft_core::files::{self, FileKind, Ref};
use weft_core::words::word;

use super::team::{boxed, btn, rows};
use crate::action::{FileAct, TeamAct};
use crate::gpui::{Element, div, palette};
use crate::team::{FileState, Making};
use crate::team_lines::{Look, PANEL};

/// The team as its folder reads so far: its rows, or its test round live,
/// and what starts it, in the accent when `team.md` changed.
fn team(project: &Path, m: &Making) -> Element {
    match &m.team {
        Some(team) => {
            let look = Look { sketch: m.sketch, ..PANEL };
            rows(project, None, &team.rows, &team.starts, look, m.changed("team.md"))
        }
        None => div().layer("team rows").self_stretch().bg(palette::SURFACE).border(palette::LINE),
    }
}

/// An eyebrow over the panel's boxes, its gap theirs.
fn label(text: &str, top: u32) -> Element {
    div()
        .self_stretch()
        .style("padding-top", format!("{top}px"))
        .font_mono()
        .font_size(11)
        .font_weight(600)
        .color(palette::DIM)
        .text(text.to_string())
}

/// A file of the team, opened in the viewer beside the pane as a file its
/// agent named; one taken out is only said.
fn file_row(project: &Path, pane: u32, folder: &str, file: &str, state: FileState) -> Element {
    let colour = match state {
        FileState::New => palette::TEAL,
        FileState::Changed => palette::BLUE_BORDER,
        FileState::Gone => palette::MUTED,
        FileState::Same | FileState::Unknown => palette::TEXT,
    };
    let row = div().layer(format!("file {file}"));
    let row = if state == FileState::Gone {
        row
    } else {
        let path = format!("{folder}/{file}");
        let kind = files::kind_named(&path).unwrap_or(FileKind::Other);
        let file = Ref { path, kind, size: 0, modified: 0 };
        row.on_click(FileAct::Open { project: project.to_path_buf(), pane, file })
    };
    row.self_stretch()
        .h(32)
        .flex_row()
        .items_center()
        .gap(10)
        .pad(0, 12)
        .font_mono()
        .font_size(12)
        .child(div().flex_1().style("min-width", "0px").text(file.to_string()))
        .child(div().shrink_0().color(colour).text(crate::team::file_said(state)))
}

/// A button of the panel, drawn faint and doing nothing while it may not go.
fn panel_btn(layer: &str, label: &str, act: TeamAct, primary: bool, may: bool) -> Element {
    let el = btn(layer, label, act, primary, false);
    if may {
        return el;
    }
    let mut el = el.style("opacity", "0.45");
    el.action = None;
    el
}

/// The panel beside the making pane `pane` of `project`.
pub fn render_making(project: &Path, pane: u32, m: &Making) -> Element {
    let files = m.files.iter().map(|(f, s)| file_row(project, pane, &m.folder, f, *s));
    let files = files.collect::<Vec<_>>();
    let files = (!files.is_empty()).then(|| boxed("files", files));
    let eyebrow = if m.trial { word("team.test_round_label") } else { word("team.team_label") };
    let test_label = if m.testing { word("team.testing_button") } else { word("team.test") };
    let test = TeamAct::Test { project: project.to_path_buf(), pane };
    let save = TeamAct::Save { project: project.to_path_buf(), pane };
    let acts = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .justify_end()
        .child(panel_btn("btn Test", test_label, test, false, m.ready && !m.testing))
        .child(crate::waiting::waiting_button(
            panel_btn("btn Save", word("team.save"), save, true, m.ready),
            &m.saving,
            palette::CANVAS,
            std::time::Instant::now(),
        ));
    div()
        .layer("making")
        .w(340)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .gap(8)
        .style("min-height", "0px")
        .style("overflow-y", "auto")
        .child(label(eyebrow, 0))
        .child(team(project, m))
        .child(label(word("team.files_label"), 6))
        .children(files)
        .child(div().flex_1())
        .child(acts)
}
