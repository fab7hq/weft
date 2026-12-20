//! A project's own settings, from its row's ⋯: only what differs from every
//! project's, each beside every project's value, with Reset; "+ Change a
//! setting here" adds one. Turbo is every project's only, so never here.

use std::path::Path;

use serde_json::Value;
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{Entry, choices, control, entries, now, shown, switch};
use crate::action::SheetAct;
use crate::gpui::{Element, div, palette};
use crate::ui::{close_button, note, row_list, sheet, sheet_body, sheet_foot, sheet_head};

pub(super) fn render(props: &SheetProps, project: &Path) -> Element {
    let name = props.listed(project).map_or_else(
        || project.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        |l| l.project.name.clone(),
    );
    let all = entries();
    let adding = props.choice == Some("add");
    // What this project sets, and the one whose choices were opened to add it.
    let shown_here: Vec<&Entry> = all
        .iter()
        .filter(|e| {
            !now(props, Some(project), e.key).is_null()
                || props.choice == Some(e.key.join(".").as_str())
        })
        .collect();
    let mut rows: Vec<Element> = shown_here.iter().map(|e| row(props, project, e)).collect();
    rows.extend(ringframe_rows(props, project));
    let mut body = sheet_body();
    let client = props.client(project);
    if !rows.is_empty() {
        body = body.child(row_list(rows));
    } else {
        body =
            body.child(note(fill("desktop.project.none", &[("project", &name)]), palette::MUTED));
    }
    body = body.child(
        div()
            .layer("project add")
            .on_click(SheetAct::AddProjectSetting)
            .font_size(13)
            .color(palette::BLUE_BORDER)
            .text(word("desktop.project.add")),
    );
    if adding {
        let mut list = div().layer("choices add").self_stretch().flex_col().border(palette::LINE);
        let addable = all.iter().filter(|e| now(props, Some(project), e.key).is_null()).map(|e| {
            (e.name.clone(), e.label.clone(), e.key.iter().map(|k| k.to_string()).collect())
        });
        for (name, label, key) in addable {
            list = list.child(
                div()
                    .layer(format!("choice {name}"))
                    .on_click(SheetAct::OpenChoice(key))
                    .self_stretch()
                    .pad(8, 14)
                    .font_size(13)
                    .text(label),
            );
        }
        body = body.child(list);
    }
    body = body.children(crate::decisions_view::settings(client));
    body = body.child(crate::skip_view::settings(project, client));
    // A Seal's Git note: this project's only, off unless turned on (17.19).
    let on = now(props, Some(project), &["export", "git_note"]) == Value::Bool(true);
    let act = SheetAct::GitNote { project: project.to_path_buf(), on: !on };
    let blue = (palette::SELECTED_BG, palette::BLUE_BORDER, palette::BLUE_BORDER);
    body = body
        .child(crate::ui::section_label(word("export.section")))
        .child(row_list(vec![switch(
            "Git note",
            act,
            word("export.git_note"),
            word("export.git_note_what"),
            super::menu::badge("setting badge", on, blue),
        )]))
        .child(note(word("export.foot"), palette::DIM));
    let key = crate::keys::hint_here(crate::keys::Shortcut::Settings);
    body = body.child(note(fill("desktop.project.foot", &[("key", &key)]), palette::DIM));
    sheet(
        "sheet Project settings",
        // What differs, said beside the title.
        sheet_head(fill("desktop.project.title", &[("project", &name)]), None).child(
            div()
                .flex_1()
                .font_size(13)
                .color(palette::MUTED)
                .text(word("desktop.project.differs")),
        ),
        body,
        sheet_foot(Vec::new(), vec![close_button()]),
    )
}

/// One setting of the project's: every project's value beside it, and Reset.
fn row(props: &SheetProps, project: &Path, e: &Entry) -> Element {
    let every = shown(props, e.kind, e.key, &now(props, None, e.key));
    let key: Vec<String> = e.key.iter().map(|k| k.to_string()).collect();
    div()
        .layer(format!("project setting {}", e.key.join(".")))
        .self_stretch()
        .flex_col()
        .child(
            div()
                .self_stretch()
                .flex_row()
                .gap(12)
                .pad(11, 16)
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .flex_col()
                        .gap(2)
                        .child(div().font_weight(600).font_size(14).text(e.label.clone()))
                        .child(
                            div()
                                .font_size(12)
                                .color(palette::MUTED)
                                .text(fill("desktop.project.every", &[("value", &every)])),
                        ),
                )
                .child(control(props, Some(project), e))
                .child(
                    div()
                        .layer("reset")
                        .on_click(SheetAct::Choose {
                            project: Some(project.to_path_buf()),
                            key,
                            value: None::<Value>,
                        })
                        .font_size(12)
                        .color(palette::BLUE_BORDER)
                        .text(word("act.reset")),
                ),
        )
        .children(choices(props, Some(project), e))
}

/// What judges must not do, as this project sets it, beside every project's,
/// with Reset.
fn ringframe_rows(props: &SheetProps, project: &Path) -> Vec<Element> {
    let mine = now(props, Some(project), &["ringframe"]);
    let key = |parts: &[&str]| parts.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let mut rows = Vec::new();
    if let Some(deny) = mine["eval"]["deny"].as_array() {
        let n = deny.len().to_string();
        rows.push(ring_row(
            props,
            "ringframe.deny",
            word("desktop.settings.judges").to_string(),
            word("desktop.settings.judges_own").to_string(),
            n,
            (key(&["ringframe", "eval", "deny"]), project),
            Vec::new(),
        ));
    }
    rows
}

/// A RingFrame row of the project's: its value, every project's beside it,
/// its choices when open, and Reset.
fn ring_row(
    props: &SheetProps,
    name: &str,
    label: String,
    every: String,
    value: String,
    (key, project): (Vec<String>, &Path),
    options: Vec<(String, SheetAct)>,
) -> Element {
    let dotted = key.join(".");
    let open = props.choice == Some(dotted.as_str());
    let mut el = div().layer(format!("project setting {name}")).self_stretch().flex_col().child(
        div()
            .self_stretch()
            .flex_row()
            .gap(12)
            .pad(11, 16)
            .items_center()
            .child(
                div()
                    .flex_1()
                    .flex_col()
                    .gap(2)
                    .child(div().font_weight(600).font_size(14).text(label))
                    .child(
                        div()
                            .font_size(12)
                            .color(palette::MUTED)
                            .text(fill("desktop.project.every", &[("value", &every)])),
                    ),
            )
            .child(
                div()
                    .layer("setting value")
                    .on_click(SheetAct::OpenChoice(key.clone()))
                    .w(190)
                    .pad(6, 10)
                    .border(palette::BLUE_BORDER)
                    .font_size(13)
                    .color(palette::BLUE_BORDER)
                    .text(if options.is_empty() { value } else { format!("{value} ▾") }),
            )
            .child(
                div()
                    .layer("reset")
                    .on_click(SheetAct::Choose {
                        project: Some(project.to_path_buf()),
                        key,
                        value: None,
                    })
                    .font_size(12)
                    .color(palette::BLUE_BORDER)
                    .text(word("act.reset")),
            ),
    );
    if open && !options.is_empty() {
        let mut list = div()
            .layer(format!("choices {dotted}"))
            .self_stretch()
            .flex_col()
            .bg(palette::SURFACE_ALT)
            .border_top(palette::LINE);
        for (title, act) in options {
            list = list.child(
                div()
                    .layer(format!("choice {title}"))
                    .on_click(act)
                    .self_stretch()
                    .pad(8, 32)
                    .font_size(13)
                    .text(title),
            );
        }
        el = el.child(list);
    }
    el
}
