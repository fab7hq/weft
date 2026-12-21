//! What of a project stands behind its row's ⋯: the person's decisions in it,
//! and the files an Eval should skip.

use std::path::Path;

use weft_core::words::fill;

use super::SheetProps;
use crate::gpui::Element;
use crate::ui::{close_button, sheet, sheet_body, sheet_foot, sheet_head};

pub(super) fn render(props: &SheetProps, project: &Path) -> Element {
    let name = props.listed(project).map_or_else(
        || project.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        |l| l.project.name.clone(),
    );
    let client = props.client(project);
    sheet(
        "sheet Project settings",
        sheet_head(fill("desktop.project.title", &[("project", &name)]), None),
        sheet_body()
            .children(crate::decisions_view::settings(client))
            .child(crate::skip_view::settings(project, client)),
        sheet_foot(Vec::new(), vec![close_button()]),
    )
}
