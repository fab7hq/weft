//! The bell's Notifications: every agent whose turn waits for the person,
//! and every team's card and staged step, each a click from where it is.
//! Unread first, then read, each newest first.

use weft_core::sessions::{clock, day_time};
use weft_core::words::{self, word};

use crate::action::{Notified, WindowAct};
use crate::gpui::{Element, div, palette, svg_el};

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Where it is: its project or team, then its agent or work.
    pub place: String,
    pub title: String,
    /// When it came, in milliseconds, and as its row says it.
    pub at: i64,
    pub when: String,
    pub read: bool,
    pub about: Notified,
}

/// A notice's time: its time of day today, else with its day.
pub fn said_at(at: i64, now: i64, zone: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let time = clock(at + zone);
    let said = day_time(at, now, zone);
    if said == words::fill("time.today", &[("time", &time)]) { time } else { said }
}

/// Unread first, then read, each newest first.
pub fn sort(notices: &mut [Notice]) {
    notices.sort_by_key(|n| (n.read, std::cmp::Reverse(n.at)));
}

/// How many are unread: the bell's count.
pub fn unread(notices: &[Notice]) -> usize {
    notices.iter().filter(|n| !n.read).count()
}

/// Mark all as read's two ticks.
const READ_ALL: &str = concat!(
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" "##,
    r##"fill="none" stroke="#58a6ff" stroke-width="1.5" stroke-linecap="round" "##,
    r##"stroke-linejoin="round"><path d="M1.5 8.5l3 3 6-7"/><path d="M8 11.5l6-7"/></svg>"##
);

/// Notifications, open under the bell: its head with Mark all as read, and
/// the list, which scrolls.
pub fn render(notices: &[Notice]) -> Element {
    let read_all = div()
        .layer("btn Mark all as read")
        .on_click(WindowAct::ReadAllNotices)
        .shrink_0()
        .flex_row()
        .gap(6)
        .h(32)
        .pad(0, 10)
        .items_center()
        .font_size(13)
        .font_weight(600)
        .color(palette::BLUE_BORDER)
        .child(svg_el(READ_ALL.to_string()).w(16).h(16))
        .child(div().text(word("notice.read_all")));
    let head = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .style("padding", "8px 8px 8px 14px")
        .border_bottom(palette::LINE)
        .child(div().flex_1().font_size(15).font_weight(600).text(word("notice.title")))
        .child(read_all);
    let mut list = div()
        .layer("notices list")
        .self_stretch()
        .flex_col()
        .style("max-height", "420px")
        .style("overflow-y", "auto");
    if notices.is_empty() {
        list = list.child(
            div()
                .pad(12, 14)
                .font_size(13)
                .color(palette::MUTED)
                .text(word("why.nothing_needs_you")),
        );
    }
    let n = notices.len();
    for (i, notice) in notices.iter().enumerate() {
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

/// A notification's row: ■ unread or ○ read, where it is, what it says,
/// when, and ›.
fn row(n: &Notice) -> Element {
    let (mark, mark_colour, title_colour) = match n.read {
        false => ("■", palette::AMBER, palette::TEXT),
        true => ("○", palette::DIM, palette::MUTED),
    };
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
        .child(div().font_size(14).color(title_colour).text(n.title.clone()));
    div()
        .layer(format!("notice {}", n.place))
        .on_click(WindowAct::OpenNotice(n.about.clone()))
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_start()
        .pad(10, 14)
        .child(
            div()
                .w(14)
                .shrink_0()
                .style("padding-top", "4px")
                .font_mono()
                .font_size(10)
                .color(mark_colour)
                .text(mark),
        )
        .child(text)
        .child(
            div()
                .shrink_0()
                .style("padding-top", "2px")
                .font_mono()
                .font_size(11)
                .color(palette::DIM)
                .style("white-space", "nowrap")
                .text(n.when.clone()),
        )
        .child(div().w(12).shrink_0().color(palette::DIM).text("›"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Noon, 30 November 2026, UTC.
    const NOON: i64 = 1_796_040_000_000;
    const HOUR: i64 = 3_600_000;

    fn notice(place: &str, at: i64, read: bool) -> Notice {
        Notice {
            place: place.into(),
            title: "t".into(),
            at,
            when: String::new(),
            read,
            about: Notified::Agent { project: PathBuf::from("/w"), pane: 0 },
        }
    }

    #[test]
    fn unread_come_first_then_read_each_newest_first_and_only_unread_count() {
        let mut all = vec![
            notice("old read", 1, true),
            notice("old", 2, false),
            notice("new read", 4, true),
            notice("new", 3, false),
        ];
        sort(&mut all);
        let places: Vec<&str> = all.iter().map(|n| n.place.as_str()).collect();
        assert_eq!(places, ["new", "old", "new read", "old read"]);
        assert_eq!(unread(&all), 2);
    }

    #[test]
    fn a_notice_says_its_time_of_day_today_else_its_day() {
        assert_eq!(said_at(NOON - HOUR, NOON, 0), "11:00");
        assert_eq!(said_at(NOON - 20 * HOUR, NOON, 0), "Yesterday 16:00");
        assert_eq!(said_at(NOON - 50 * HOUR, NOON, 0), "Nov 28 10:00");
        assert_eq!(said_at(0, NOON, 0), "");
    }

    #[test]
    fn a_read_row_is_hollow_and_every_row_opens_what_it_is_about() {
        let all = [notice("weft · claude", 2, false), notice("delivery · lead", 1, true)];
        let el = render(&all);
        let row = |p: &str| el.find_layer(&format!("notice {p}")).unwrap();
        assert_eq!(row("weft · claude").all_text(), "■ weft · claude t ›");
        assert_eq!(row("delivery · lead").all_text(), "○ delivery · lead t ›");
        assert_eq!(
            row("weft · claude").action,
            Some(WindowAct::OpenNotice(all[0].about.clone()).into())
        );
        assert!(el.find_action(&WindowAct::ReadAllNotices.into()).is_some(), "Mark all as read");
    }
}
