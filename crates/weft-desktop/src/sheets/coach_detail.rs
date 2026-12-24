//! What opens from a coach's page: each time one kind of thing went wrong,
//! and what one of its changes does to the team's files.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use super::coach::proposal_acts;
use super::team::model;
use crate::action::{SheetAct, TeamAct};
use crate::gpui::{Element, div, palette};
use crate::icons::Icon;
use crate::team::{Case, Edit};
use crate::ui::{Size, row_list, section_label, sheet_body, sheet_foot, team_page_head};

fn page(layer: &str) -> Element {
    div().layer(layer).flex_1().self_stretch().flex_col()
}

fn body() -> Element {
    sheet_body().gap(14).style("padding", "12px 20px")
}

/// Each time one kind of thing went wrong since the coach's last round.
pub(super) fn render_wrong(props: &SheetProps, project: &Path, weave: &str, kind: &str) -> Element {
    let page = page("sheet CoachWrong");
    let Some(team) = model(props, project, weave) else { return page };
    let Some(coach) = &team.coach else { return page };
    // Its last round over, nothing of it is left to say.
    let wrong = coach.wrong.iter().find(|w| w.kind.as_deref() == Some(kind));
    let title = wrong.map_or(word("team.nothing_wrong"), |w| &w.title);
    let n = wrong.map_or(0, |w| w.cases.len());
    let times = match n {
        0 => String::new(),
        1 => word("team.once").to_string(),
        n => fill("team.times", &[("n", &n.to_string())]),
    };
    let since = coach.since_day.as_ref().map(|day| fill("team.since", &[("at", day)]));
    let of: Vec<String> = [Some(team.title.clone()), Some(word("team.coach").into()), since]
        .into_iter()
        .flatten()
        .collect();
    let of = of.join(" · ");
    let head = team_page_head(title, (times, palette::MUTED), of, SheetAct::Back);
    let rows: Vec<Element> = wrong.into_iter().flat_map(|w| &w.cases).map(case).collect();
    page.child(head).child(body().children((!rows.is_empty()).then(|| row_list(rows))))
}

/// One time: whom it was and when, what was said, and the work it was on,
/// which it opens.
fn case(c: &Case) -> Element {
    let who = [c.said.by.as_str(), c.said.when.as_str()];
    let who: Vec<&str> = who.into_iter().filter(|s| !s.is_empty()).collect();
    let said = div()
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(3)
        .child(section_label(who.join(" · ")))
        .child(div().font_size(14).text(c.said.text.clone()))
        .children(
            (c.title != c.said.text)
                .then(|| div().font_size(12).color(palette::MUTED).text(c.title.clone())),
        );
    let row = div().layer("case").self_stretch().flex_row().gap(12).pad(12, 16).items_start();
    let row = row.child(said);
    match &c.item {
        Some(item) => row
            .on_click(TeamAct::Work(item.clone()))
            .child(div().shrink_0().font_size(12).color(palette::BLUE_BORDER).text("›")),
        None => row,
    }
}

/// One of the coach's changes, `id` its card or its commit: each file's
/// lines, and what the person may do with it.
pub(super) fn render_change(props: &SheetProps, project: &Path, weave: &str, id: &str) -> Element {
    let page = page("sheet CoachChange");
    let Some(team) = model(props, project, weave) else { return page };
    let Some(coach) = &team.coach else { return page };
    let proposed = coach.proposed.as_ref().filter(|p| p.id == id);
    let made = coach.changes.iter().find(|c| c.commit == id);
    let (line, when, stands, edits, acts) = match (proposed, made) {
        (Some(p), _) => {
            let stands = (format!("● {}", word("team.change_proposed")), palette::TEAL);
            (&p.line, &p.when, stands, &p.edits, proposal_acts(p, Size::Sheet))
        }
        (_, Some(c)) if c.undone => {
            let stands = (format!("○ {}", word("team.change_was_undone")), palette::DIM);
            (&c.line, &c.when, stands, &c.edits, Vec::new())
        }
        (_, Some(c)) => {
            let stands = (format!("✓ {}", word("team.change_saved")), palette::TEAL);
            let act = TeamAct::Undo(c.commit.clone());
            let undo = super::team::sign("btn Undo", "team.undo", Icon::Undo, act);
            (&c.line, &c.when, stands, &c.edits, vec![undo])
        }
        // Saved or let go since: the coach's page lists what became of it.
        _ => return super::coach::render(props, project, weave),
    };
    let of = [team.title.as_str(), word("team.coach"), when].join(" · ");
    let head = team_page_head(line.clone(), stands, of, SheetAct::Back);
    let mut body = body();
    for edit in edits {
        body = body.child(section_label(edit.file.clone())).child(lines_of(edit));
    }
    let page = page.child(head).child(body);
    match acts.is_empty() {
        true => page,
        false => page.child(sheet_foot(Vec::new(), acts)),
    }
}

fn lines_of(edit: &Edit) -> Element {
    let line = |(sign, text): &(char, String)| {
        let colour = match sign {
            '+' => palette::TEAL,
            '-' => palette::RED,
            _ => palette::MUTED,
        };
        div()
            .self_stretch()
            .style("white-space", "pre-wrap")
            .color(colour)
            .text(format!("{sign} {text}"))
    };
    div()
        .layer(format!("edit {}", edit.file))
        .self_stretch()
        .shrink_0()
        .flex_col()
        .pad(10, 16)
        .font_mono()
        .style("font-size", "12.5px")
        .style("line-height", "20px")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .children(edit.lines.iter().map(line))
}
