//! Start an agent in a project: one of the agent apps, the first that can
//! start picked. One that cannot says why.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{SheetAct, TreeAct};
use crate::gpui::{Element, div, palette};
use crate::icons::Icon;
use crate::ui::{Size, Tone, button, icon_only, sheet, sheet_body, sheet_foot};

pub(super) fn render(props: &SheetProps, project: &Path, picked: Option<&str>) -> Element {
    let name = crate::daemon::ProjectClient::name_of(project);
    let head = div()
        .self_stretch()
        .shrink_0()
        .flex_row()
        .items_center()
        .pad(12, 20)
        .border_bottom(palette::LINE)
        .child(
            div()
                .flex_1()
                .font_weight(600)
                .font_size(16)
                .text(fill("web.start.in", &[("project", &name)])),
        )
        .child(icon_only("start close", Icon::Close, word("act.cancel")).on_click(SheetAct::Close));
    let mut list = div()
        .layer("start list")
        .self_stretch()
        .flex_col()
        .pad(4, 0)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners();
    for h in props.harnesses.iter() {
        let why = (props.not_ready)(&h.name);
        let on = picked == Some(&h.name);
        let colour = match (why, on) {
            (Some(_), _) => palette::MUTED,
            (None, true) => palette::BLUE_BORDER,
            (None, false) => palette::TEXT,
        };
        let mut row = div()
            .layer(format!("start {}", h.name))
            .role("radio")
            .self_stretch()
            .flex_row()
            .gap(10)
            .items_center()
            .pad(12, 12)
            .bg(if on { palette::SELECTED_BG } else { "transparent" })
            .child(radio(on))
            .child(div().flex_1().font_size(15).color(colour).text(h.name.clone()));
        row = match why {
            Some(why) => {
                row.child(div().font_size(12).color(palette::MUTED).text(word(why).to_lowercase()))
            }
            None => row.on_click(SheetAct::PickStart(h.name.clone())),
        };
        list = list.child(row);
    }
    let start = picked.map(|h| {
        let act = TreeAct::StartAgent { project: project.to_path_buf(), harness: h.to_string() };
        button("btn Start", word("act.start"), act, Tone::Primary, Size::Sheet)
    });
    sheet(
        "sheet Start",
        head,
        sheet_body()
            .gap(14)
            .pad(20, 20)
            .child(div().font_size(15).color(palette::MUTED).text(word("start.runs")))
            .child(list),
        sheet_foot(Vec::new(), start.into_iter().collect()),
    )
}

/// A box to pick one by: filled with the ring left when picked.
fn radio(on: bool) -> Element {
    let mut outer =
        div().w(12).h(12).shrink_0().flex_row().items_center().justify_center().border(if on {
            palette::BLUE_BORDER
        } else {
            palette::LINE_HOVER
        });
    if on {
        outer = outer.child(div().w(6).h(6).bg(palette::BLUE_BORDER));
    }
    outer
}
