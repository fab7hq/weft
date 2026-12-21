//! One of a team's agents: how it stands, and its file, read only. It is
//! changed with Change, by the person's agent.

use std::path::Path;

use weft_core::words::word;

use super::SheetProps;
use super::team::{colour, model};
use crate::action::TeamAct;
use crate::gpui::{Element, div, palette};
use crate::ui::{section_label, sheet_body, team_page_head};

pub(super) fn render(props: &SheetProps, project: &Path, weave: &str, agent: &str) -> Element {
    let page = div().layer("sheet TeamAgent").flex_1().self_stretch().flex_col();
    let view = props.client(project).and_then(|c| c.weaves.iter().find(|w| w["weave"] == weave));
    let (Some(view), Some(team)) = (view, model(props, project, weave)) else { return page };
    let close = TeamAct::Show { project: project.to_path_buf(), weave: weave.to_string() };
    let Some(a) = crate::team::member(view, agent) else {
        // Taken out of the team since.
        let gone = (word("team.file_gone").to_string(), palette::DIM);
        return page.child(team_page_head(agent, gone, team.title, close));
    };
    let state = team.rows.lines.iter().find(|l| l.name == agent).and_then(|l| l.state.clone());
    let stands = state.map_or((String::new(), palette::DIM), |(said, tone)| (said, colour(tone)));
    let of: Vec<&str> =
        [team.title.as_str(), a.app.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    let words = div().style("max-width", "720px").child(crate::markdown_view::message(&a.body));
    let body = sheet_body()
        .gap(8)
        .style("padding", "12px 20px")
        .child(section_label(a.file.clone()))
        .child(words);
    page.child(team_page_head(a.name.clone(), stands, of.join(" · "), close)).child(body)
}
