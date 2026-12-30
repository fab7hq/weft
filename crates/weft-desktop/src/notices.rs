//! The bell's Notifications: grouped by type, each group under its type's
//! icon, each notification with its state and a click from what it is about.

use weft_core::notice::{Kind, State};
use weft_core::sessions::when;
use weft_core::words::word;

use crate::action::{Notified, WindowAct};
use crate::gpui::{Element, div, palette};
use crate::icons::{Icon, icon};

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// What it is put away by, the same on every device.
    pub id: String,
    pub kind: Kind,
    pub state: State,
    /// Where it is: its project or team, then its agent or work.
    pub place: String,
    pub title: String,
    /// When it came, in milliseconds, and as its row says it.
    pub at: i64,
    pub when: String,
    pub about: Notified,
}

/// A notice's time: its time of day today, else with its day.
pub fn said_at(at: i64, now: i64, zone: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    when(at, now, zone)
}

/// Notifications, open under the bell: its head, with Clear while one asks
/// nothing, and the list, which scrolls.
pub fn render(notices: &[Notice]) -> Element {
    let mut head = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .style("padding", "8px 8px 8px 14px")
        .border_bottom(palette::LINE)
        .child(div().flex_1().font_size(15).font_weight(600).text(word("notice.title")));
    if notices.iter().any(|n| n.state != State::Asks) {
        head = head.child(clear());
    }
    let mut list = div()
        .layer("notices list")
        .self_stretch()
        .flex_col()
        .style("max-height", "420px")
        .style("overflow-y", "auto");
    if notices.is_empty() {
        list = list
            .child(div().pad(12, 14).font_size(13).color(palette::MUTED).text(word("notice.none")));
    }
    let n = notices.len();
    for (i, notice) in notices.iter().enumerate() {
        if i == 0 || notices[i - 1].kind != notice.kind {
            list = list.child(group(notice.kind));
        }
        let row = row(notice);
        list = list.child(if i + 1 < n { row.border_bottom(palette::LINE) } else { row });
    }
    div()
        .layer("notifications")
        .style("position", "absolute")
        .style("top", "4px")
        // Its right edge under the bell's.
        .style("right", "58px")
        .w(440)
        .flex_col()
        .style("overflow", "hidden")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .child(head)
        .child(list)
}

/// Every notification that asks nothing, put away.
fn clear() -> Element {
    div()
        .layer("btn Clear")
        .role("button")
        .on_click(WindowAct::ClearNotices)
        .shrink_0()
        .h(32)
        .pad(0, 8)
        .flex_row()
        .items_center()
        .font_size(13)
        .font_weight(600)
        .color(palette::BLUE_BORDER)
        .text(word("notice.clear"))
}

/// The head of a type's notifications: its icon and its name.
fn group(kind: Kind) -> Element {
    let sign = match kind {
        Kind::Agent => Icon::Agent,
        Kind::Team => Icon::Team,
        Kind::Eval => Icon::Eval,
        Kind::Remote => Icon::Remote,
        Kind::Project => Icon::Project,
        Kind::Update => Icon::Update,
    };
    div()
        .layer(format!("notice type {}", kind.title()))
        .self_stretch()
        .shrink_0()
        .flex_row()
        .items_center()
        .gap(10)
        .h(32)
        .pad(0, 14)
        .bg(palette::CANVAS)
        .border_bottom(palette::LINE)
        .child(div().w(18).shrink_0().flex_row().justify_center().child(icon(sign, palette::MUTED)))
        .child(
            div()
                .font_mono()
                .font_size(12)
                .font_weight(600)
                .color(palette::MUTED)
                .text(kind.title()),
        )
}

fn ink(state: State) -> &'static str {
    match state {
        State::Asks => palette::AMBER,
        State::Waiting => palette::MUTED,
        State::Done => palette::TEAL,
        State::Failed => palette::RED,
        State::Available => palette::BLUE_BORDER,
    }
}

/// A notification's row: where it is over what it says, and when it came
/// over its state.
fn row(n: &Notice) -> Element {
    let text = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(2)
        .child(
            div()
                .font_mono()
                .font_size(11)
                .color(palette::MUTED)
                .style("white-space", "nowrap")
                .style("text-overflow", "ellipsis")
                .style("overflow", "hidden")
                .text(n.place.clone()),
        )
        .child(div().font_size(14).text(n.title.clone()));
    let aside = |colour, text: String| {
        div().font_mono().font_size(11).color(colour).style("white-space", "nowrap").text(text)
    };
    div()
        .layer(format!("notice {}", n.place))
        .on_click(WindowAct::OpenNotice(n.about.clone()))
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_start()
        .style("padding", "10px 14px 10px 42px")
        .child(text)
        .child(
            div()
                .shrink_0()
                .flex_col()
                .items_end()
                .gap(4)
                .child(aside(palette::DIM, n.when.clone()))
                .child(aside(ink(n.state), n.state.said().to_string()).font_weight(600)),
        )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Noon, 30 November 2026, UTC.
    const NOON: i64 = 1_796_040_000_000;
    const HOUR: i64 = 3_600_000;

    fn notice(place: &str, at: i64) -> Notice {
        Notice {
            id: place.into(),
            kind: Kind::Agent,
            state: State::Asks,
            place: place.into(),
            title: "t".into(),
            at,
            when: String::new(),
            about: Notified::Agent { project: PathBuf::from("/w"), pane: 0 },
        }
    }

    #[test]
    fn a_notice_says_its_time_of_day_today_else_its_day() {
        assert_eq!(said_at(NOON - HOUR, NOON, 0), "11:00");
        assert_eq!(said_at(NOON - 20 * HOUR, NOON, 0), "Yesterday 16:00");
        assert_eq!(said_at(NOON - 50 * HOUR, NOON, 0), "Nov 28 10:00");
        assert_eq!(said_at(0, NOON, 0), "");
    }

    #[test]
    fn every_row_opens_what_it_is_about() {
        let done = Notice { kind: Kind::Team, state: State::Done, ..notice("delivery · lead", 1) };
        let all = [notice("weft · claude", 2), done];
        let el = render(&all);
        let row = |p: &str| el.find_layer(&format!("notice {p}")).unwrap();
        assert_eq!(row("weft · claude").all_text(), "weft · claude t ■ asks");
        assert_eq!(row("delivery · lead").all_text(), "delivery · lead t ✓ done");
        assert_eq!(
            row("weft · claude").action,
            Some(WindowAct::OpenNotice(all[0].about.clone()).into())
        );
    }

    #[test]
    fn a_type_heads_its_notifications_once_and_clear_is_there_for_what_asks_nothing() {
        let done = Notice { kind: Kind::Eval, state: State::Done, ..notice("weft · codex", 3) };
        let all = [notice("a", 2), notice("b", 1), done];
        let said = render(&all).all_text();
        assert_eq!(said.matches("Agent").count(), 1, "{said}");
        assert!(said.find("Agent") < said.find("Eval"), "{said}");
        assert!(render(&all).find_layer("btn Clear").is_some());
        assert!(render(&all[..2]).find_layer("btn Clear").is_none(), "what asks stays");
    }
}
