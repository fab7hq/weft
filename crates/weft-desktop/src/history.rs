//! History in the tree's place: a project's ended sessions, each Eval with
//! what was decided on it, and the work recorded before 0.9, which is only
//! read.

use std::path::Path;

use weft_core::past::{self, Past};
use weft_core::sessions::{self, State, day};
use weft_core::words::{count, fill, word};

use crate::action::{SheetAct, TreeAct};
use crate::app::ActiveSheet;
use crate::daemon::{ProjectClient, Then};
use crate::gpui::{Element, div, palette, span};
use crate::tree_view::{earlier_more, line, now_millis, row, search_box, section, side};

pub struct HistoryProps<'a> {
    pub client: &'a ProjectClient,
    pub query: &'a str,
    /// The search field has the keyboard.
    pub searching: bool,
    /// What is open beside it: its row is the one selected.
    pub shown: Option<&'a ActiveSheet>,
}

pub fn render(p: &HistoryProps) -> Element {
    let c = p.client;
    let q = p.query.trim();
    let read = c.read.get(&Then::Past).and_then(|v| serde_json::from_value::<Past>(v.clone()).ok());
    let past = read.clone().unwrap_or_default();
    // An ended session stands in the list the daemon sends, or in its pages.
    let carried: Vec<_> = c.sessions.iter().filter(|r| r.state != State::Running).collect();
    let total = carried.len() + c.earlier + past.reviewed.len() + past.before.len();
    let head = row("history head", 40, 16, false)
        .child(
            span(format!("‹ {}", c.name))
                .layer("history back")
                .role("button")
                .on_click(TreeAct::LeaveHistory)
                .font_size(13)
                .color(palette::BLUE_BORDER),
        )
        .child(div().flex_1().font_weight(600).font_size(16).text(word("past.title")))
        .child(span(count(total)).font_mono().font_size(11).color(palette::DIM));
    let mut el = side("sidebar History").child(head).child(search_box(
        p.query,
        p.searching,
        word("past.search"),
    ));

    let now = now_millis();
    let when = |at: i64| if at > 0 { day(at, now, c.zone) } else { String::new() };
    let pages = match q {
        "" => Some(&c.earlier_rows),
        _ => c.earlier_found.as_ref().filter(|f| f.q == q),
    };
    let earlier = pages.map(|p| &p.rows[..]).unwrap_or_default();
    let ended = carried.into_iter().filter(|r| q.is_empty() || sessions::matches(r, q));
    let rows: Vec<Element> = ended
        .chain(earlier)
        .map(|r| {
            let open = matches!(p.shown, Some(ActiveSheet::SessionDetail { session, .. })
                if *session == r.id);
            let title = r.title.as_deref().unwrap_or_else(|| sessions::short(&r.id));
            let to = TreeAct::SelectAgent {
                project: c.root.clone(),
                session: r.id.clone(),
                pane: r.pane,
            };
            let said = span(word("state.ended")).color(palette::MUTED);
            one(title, &r.harness, &when(r.last), vec![said], open).on_click(to)
        })
        .collect();
    let mut any = !rows.is_empty();
    let reading = pages.is_some_and(|p| p.asking() || p.failed.is_some() || p.more_count() > 0);
    if any || reading {
        el = el.child(section("section SESSIONS", word("past.sessions"))).children(rows);
        if let Some(pages) = pages {
            el = el.children(earlier_more(&c.root, pages));
        }
    }

    let groups = [(&past.reviewed, "past.reviewed", true), (&past.before, "past.before", false)];
    for (rows, label, reviewed) in groups {
        let rows: Vec<_> = rows.iter().filter(|r| past::matches(r, q)).collect();
        if rows.is_empty() {
            continue;
        }
        any = true;
        el = el.child(section(label, word(label)));
        for r in rows {
            let (project, id) = (c.root.clone(), r.id.clone());
            let open = match p.shown {
                Some(ActiveSheet::EvalView { eval, .. }) => reviewed && *eval == r.id,
                Some(ActiveSheet::Unit { unit, .. }) => !reviewed && *unit == r.id,
                _ => false,
            };
            let to = match reviewed {
                true => TreeAct::SelectEval { project, eval: id },
                false => TreeAct::SelectWork { project, unit: id },
            };
            el = el.child(one(&r.title, &r.by, &when(r.at), said(r), open).on_click(to));
        }
    }

    if let Some(why) = c.refused.get(&Then::Past) {
        let again = SheetAct::TryAgain { project: c.root.clone(), then: Then::Past };
        let why = crate::waiting::could_not_read(why);
        return el.child(
            div().self_stretch().pad(8, 16).child(crate::waiting::failed(why, Some(again.into()))),
        );
    }
    if read.is_none() {
        return el
            .child(div().self_stretch().pad(16, 16).child(crate::waiting::loading(&[220, 180])));
    }
    if any || reading {
        return el;
    }
    let none = match q {
        "" => word("past.empty").to_string(),
        _ => fill("past.none", &[("q", q)]),
    };
    let said = div().layer("history none").self_stretch().pad(16, 16).font_size(13);
    el.child(said.color(palette::MUTED).text(none))
}

/// `rejected · broke something · 1 found`, what was found in its colour.
fn said(r: &past::Row) -> Vec<Element> {
    let decided = span(r.decided.clone()).color(palette::MUTED);
    let tone = if r.clean { palette::TEAL } else { palette::AMBER };
    let found =
        r.found.as_ref().map(|f| [span(" · ").color(palette::DIM), span(f.clone()).color(tone)]);
    std::iter::once(decided).chain(found.into_iter().flatten()).collect()
}

fn one(title: &str, by: &str, when: &str, said: Vec<Element>, selected: bool) -> Element {
    let name = div()
        .flex_row()
        .flex_1()
        .gap(5)
        .items_baseline()
        .style("min-width", "0")
        .child(line(title).font_size(13).font_weight(if selected { 600 } else { 500 }))
        .child(line(format!("· {by}")).shrink_0().font_size(13).color(palette::DIM));
    let when = span(when).shrink_0().font_mono().font_size(11).color(palette::DIM);
    let first = div().self_stretch().flex_row().gap(10).items_baseline().child(name).child(when);
    let second = line("").flex_row().font_mono().font_size(11).children(said);
    row(format!("row past {title}"), 52, 32, selected)
        .style("align-items", "flex-start")
        .style("padding", "8px 16px 8px 32px")
        .child(div().flex_1().style("min-width", "0").flex_col().gap(2).child(first).child(second))
}

/// Whether a sheet is one History opens beside itself.
pub fn opens(sheet: &ActiveSheet, root: &Path) -> bool {
    match sheet {
        ActiveSheet::Unit { project, .. }
        | ActiveSheet::WorkDetail { project, .. }
        | ActiveSheet::SealDetail { project, .. }
        | ActiveSheet::SessionDetail { project, .. }
        | ActiveSheet::EvalView { project, .. } => project == root,
        _ => false,
    }
}
