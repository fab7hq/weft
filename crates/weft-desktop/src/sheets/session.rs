//! An ended session: what was said in it, and Resume.

use std::path::Path;

use weft_core::sessions::{State, day_time, short};
use weft_core::words::{fill, word};

use super::{SheetProps, with_file};
use crate::action::SheetAct;
use crate::gpui::{Element, div, palette};
use crate::tree_view::{clock, now_millis};
use crate::ui::{note, page_head, sheet, sheet_body, sheet_head};

/// The foot of an ended session that cannot be resumed: why, in its band.
fn why_foot(why: String, tone: &str) -> Element {
    div()
        .layer("resume foot")
        .self_stretch()
        .shrink_0()
        .flex_row()
        .justify_center()
        .pad(14, 20)
        .bg(palette::SURFACE_ALT)
        .border_top(palette::LINE)
        .child(note(why, tone))
}

pub(super) fn render(props: &SheetProps, project: &Path, session: &str) -> Element {
    let client = props.client(project);
    let Some((c, r)) = client.and_then(|c| Some((c, c.session(session)?))) else {
        // A team's step's session, in no list: what was said in it, read
        // only.
        if let (Some((harness, id)), Some(talk)) = (session.split_once('/'), props.talk.clone()) {
            let stands = (word("state.ended").to_string(), palette::DIM);
            let team = client.and_then(|c| crate::team::team_of_session(&c.weaves, session));
            let team = crate::team::title_of(&team.unwrap_or_default());
            let page = sheet(
                "sheet SessionDetail",
                page_head(short(id).to_string(), stands, harness.to_string()),
                talk,
                why_foot(fill("session.team_step", &[("team", &team)]), palette::DIM),
            );
            return with_file(props, project, page);
        }
        return sheet(
            "sheet SessionDetail",
            sheet_head(short(session), None),
            sheet_body().child(note(word("desktop.session.gone"), palette::MUTED)),
            div(),
        );
    };
    let now = now_millis();
    let (from, to) = (day_time(r.started, now, c.zone), day_time(r.last, now, c.zone));
    // Within one day, its end is a time alone.
    let same_day = from.rsplit_once(' ').map(|f| f.0) == to.rsplit_once(' ').map(|t| t.0);
    let to = if same_day { clock(r.last, c.zone) } else { to };
    let span = fill("past.span", &[("from", &from), ("to", &to)]);
    let stands = word(if r.state == State::Running { "state.running" } else { "state.ended" });
    let title = r.title.clone().unwrap_or_else(|| short(&r.id).to_string());
    let of = format!("{} · {span}", r.called());
    let head = page_head(title, (stands.to_string(), palette::DIM), of);
    let foot = match (r.state, r.resumable) {
        // It runs, and not in Weft: one writer to a session.
        (State::Running, _) => Err(fill("why.elsewhere", &[("harness", &r.harness)])),
        (_, false) => Err(word("resume.nothing").to_string()),
        _ => Ok(SheetAct::Resume {
            project: project.to_path_buf(),
            harness: r.harness.clone(),
            session: r.id.clone(),
        }),
    };
    let foot = match foot {
        Ok(resume) => crate::session_view::resume_foot(resume),
        Err(why) => why_foot(why, palette::AMBER),
    };
    let page = sheet("sheet SessionDetail", head, props.talk.clone().unwrap_or_else(div), foot);
    with_file(props, project, page)
}
