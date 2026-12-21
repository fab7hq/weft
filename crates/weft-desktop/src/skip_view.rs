//! Files an Eval should skip, in its dialog, each with the line that keeps it
//! out; and what an Eval counted and did not read, on its page.

use std::path::Path;

use weft_core::skip::{Finding, Fix, NotRead};
use weft_core::words::{count, fill, word};

use crate::action::SheetAct;
use crate::daemon::{ProjectClient, Then};
use crate::gpui::{Element, Run, div, palette, rich, span};
use crate::ui::{Size, Tone, button};

/// Text on one line, cut with an ellipsis where it does not fit.
fn one_line(e: Element) -> Element {
    e.style("min-width", "0")
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
}

/// A size of text as a person reads it: "48 MB".
fn size(bytes: u64) -> String {
    let mb = count((bytes.saturating_add(500_000) / 1_000_000).max(1) as usize);
    fill("size.mb", &[("n", &mb)])
}

/// What a finding holds, said after its path: "329 files Git does not
/// track", "13,708 data files (json)".
fn what(f: &Finding) -> String {
    let n = count(f.files);
    match f.kind.as_str() {
        "untracked_bulk" => fill("skip.untracked", &[("n", &n)]),
        "data_bulk" if !f.kinds_of_files.is_empty() => {
            let kinds: Vec<&str> =
                f.kinds_of_files.iter().take(3).map(|(ext, _)| ext.as_str()).collect();
            fill("skip.data_files", &[("n", &n), ("kinds", &kinds.join(", "))])
        }
        "committed_build" => fill("skip.built", &[("n", &n)]),
        "committed_media" => fill("skip.media", &[("n", &n)]),
        "large_text" => fill("skip.large_text", &[("size", &size(f.bytes))]),
        _ => files(f.files),
    }
}

fn files(n: usize) -> String {
    if n == 1 { word("reads.one_file").into() } else { fill("reads.files", &[("n", &count(n))]) }
}

/// The Eval dialog's "Skip?": the files this work may not need read, each
/// finding with its line and the button that writes it. None with none.
pub fn offered(
    project: &Path,
    unit: &str,
    client: &ProjectClient,
    mut findings: Vec<Finding>,
) -> Option<Element> {
    findings.retain(|f| f.fix.is_some());
    if findings.is_empty() {
        return None;
    }
    let total = findings.iter().map(|f| f.files).sum();
    let head = crate::eval_dialog::row(
        "dialog.eval.skip",
        span(files(total)),
        word("dialog.eval.skip_what").to_string(),
    );
    // Written, it is read again: its button waits for both.
    let reading = client.owes(&Then::Review { unit: unit.to_string() });
    let writing = |fix: &Fix| {
        reading || client.owes(&Then::SkipAdd { file: fix.file.clone(), line: fix.line.clone() })
    };
    let rows = findings.iter().filter_map(|f| {
        let fix = f.fix.as_ref()?;
        Some(finding_row(project, f, fix, writing(fix)))
    });
    let refused = client
        .skip_refused
        .clone()
        .map(|why| div().layer("skip refused").font_size(13).color(palette::AMBER).text(why));
    let list = div()
        .self_stretch()
        .flex_col()
        .style("padding", "0 0 0 92px")
        .children(rows)
        .children(refused);
    Some(div().layer("eval skip").self_stretch().flex_col().child(head).child(list))
}

/// One finding: its mark, its path and what it holds, the line that keeps it
/// out, and the button that writes it, named for the file it goes in.
fn finding_row(project: &Path, f: &Finding, fix: &Fix, writing: bool) -> Element {
    let text = format!("{} {}", f.path, what(f));
    let path = Run { mono: true, color: Some(palette::TEXT), ..Run::default() };
    let muted = Run { color: Some(palette::MUTED), ..Run::default() };
    let runs = vec![(0..f.path.len(), path), (f.path.len()..text.len(), muted)];
    let line = div()
        .layer("finding line")
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_baseline()
        .font_size(12)
        .child(div().w(104).shrink_0().font_mono().color(palette::DIM).text(fix.file.clone()))
        .child(one_line(
            div()
                .layer("line")
                .font_mono()
                .color(palette::TEXT)
                .bg(palette::TERMINAL_BG)
                .pad(1, 6)
                .style("border-radius", format!("{}px", palette::RADIUS_CONTROL))
                .text(fix.line.clone()),
        ));
    let act = if writing {
        div().layer("writing").shrink_0().child(crate::waiting::dot())
    } else {
        let ignores = fix.file == ".gitignore";
        let said = word(if ignores { "skip.add_ignore" } else { "skip.add_attributes" });
        let add = SheetAct::SkipAdd {
            project: project.to_path_buf(),
            file: fix.file.clone(),
            line: fix.line.clone(),
        };
        button(format!("btn {said}"), said, add, Tone::Plain, Size::Row).shrink_0()
    };
    let mark = div().layer("mark").w(14).shrink_0().style("text-align", "center").font_mono();
    div()
        .layer(format!("finding {}", f.path))
        .self_stretch()
        .flex_row()
        .gap(12)
        .items_center()
        .pad(8, 0)
        .font_size(13)
        .child(mark.font_size(11).color(palette::AMBER).text("■"))
        .child(
            div()
                .flex_1()
                .style("min-width", "0")
                .flex_col()
                .gap(4)
                .child(one_line(rich(text, runs).layer("finding said").self_stretch()))
                .child(line),
        )
        .child(act)
}

/// Where the files of one kind are: one folder, a few files side by side,
/// or the largest folder and how many others.
fn folders_of(groups: &[&NotRead]) -> Element {
    let place = |text: String| {
        one_line(div().font_mono().style("font-size", "12.5px").color(palette::MUTED).text(text))
    };
    let named: Vec<&str> =
        groups.iter().map(|g| g.folder.as_str()).filter(|f| !f.is_empty()).collect();
    let row = div().flex_1().flex_row().gap(4).items_baseline();
    let Some(first) = named.first() else { return row };
    if groups.len() <= 3 && groups.iter().all(|g| g.files == 1) {
        return row.child(place(named.join(" · ")));
    }
    let others = groups.len() - 1;
    let said = match others {
        0 => None,
        1 => Some(word("not_read.other_folder").to_string()),
        n => Some(fill("not_read.other_folders", &[("n", &count(n))])),
    };
    row.child(place(first.to_string())).children(
        said.map(|s| div().shrink_0().color(palette::MUTED).style("white-space", "nowrap").text(s)),
    )
}

/// An Eval's "Not read": what its readers counted and did not read, by
/// kind, each with where it is. None when it read every file.
pub fn not_read(list: &[NotRead]) -> Option<Element> {
    if list.is_empty() {
        return None;
    }
    let total: usize = list.iter().map(|g| g.files).sum();
    let counted = match total {
        1 => word("not_read.counted_one").to_string(),
        n => fill("not_read.counted", &[("n", &count(n))]),
    };
    let head = div()
        .layer("not read head")
        .self_stretch()
        .flex_row()
        .gap(8)
        .items_center()
        .style("padding", "0 0 6px 0")
        .border_bottom(palette::LINE)
        .child(div().font_weight(600).text(word("not_read.title")))
        .child(div().color(palette::DIM).text(format!("· {counted}")));
    let kinds: Vec<(&str, Vec<&NotRead>)> = ["generated", "vendored", "binary", "lock"]
        .into_iter()
        .map(|k| (k, list.iter().filter(|g| g.kind == k).collect::<Vec<_>>()))
        .filter(|(_, groups)| !groups.is_empty())
        .collect();
    let n = kinds.len();
    let mut section =
        div().layer("not read").self_stretch().flex_col().style("padding", "4px 0 0 0").child(head);
    for (i, (kind, groups)) in kinds.iter().enumerate() {
        let files: usize = groups.iter().map(|g| g.files).sum();
        let row = div()
            .layer(format!("not read {kind}"))
            .self_stretch()
            .flex_row()
            .gap(16)
            .items_baseline()
            .pad(7, 0)
            .child(
                div()
                    .w(140)
                    .shrink_0()
                    .text(fill(&format!("reads.{kind}"), &[("n", &count(files))])),
            )
            .child(folders_of(groups));
        section = section.child(if i + 1 < n { row.border_bottom(palette::LINE) } else { row });
    }
    Some(section)
}
