//! Settings › Voice: the languages this computer reads speech in.

use weft_core::voice::{Row, State, View, megabytes};
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{group, link};
use crate::action::{Focus, SheetAct};
use crate::gpui::{Element, div, input_el, palette};
use crate::icons::Icon;
use crate::ui::{Size, Tone, button, icon_only};

/// The field a language is looked for in.
fn find() -> Vec<String> {
    ["voice", "find"].map(String::from).to_vec()
}

pub(super) fn render(props: &SheetProps) -> Element {
    let page = div().layer("voice settings").self_stretch().flex_col();
    let Some(v) = props.links().find_map(|c| c.voice.as_ref()) else { return page };
    let finds = props.setting_editing == Some(&find());
    let add = link("add language", SheetAct::EditSetting(find()), word("voice.add"));
    page.child(group(word("voice.languages"), (!finds).then_some(add)))
        .children(v.added().map(language))
        .children(finds.then(|| finder(props, v)))
}

fn row(layer: impl Into<String>) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(10, 0)
        .border_bottom(palette::LINE)
}

fn size(bytes: u64) -> String {
    fill("voice.size", &[("n", &megabytes(bytes).to_string())])
}

fn number(said: String) -> Element {
    div().shrink_0().font_mono().font_size(12).color(palette::MUTED).text(said)
}

/// A language's pack: here, on its way, or not downloaded.
fn language(p: &Row) -> Element {
    let off = |sign, says: String| {
        let el = icon_only(format!("remove {}", p.id), sign, &says);
        el.on_click(SheetAct::VoiceRemove(p.id.clone()))
    };
    let remove = || off(Icon::Bin, fill("voice.remove", &[("name", &p.name)]));
    let name = div().flex_1().style("min-width", "0").font_size(14).text(p.name.clone());
    let row = row(format!("language {}", p.id));
    match p.state {
        State::Coming => {
            let share = p.got as f64 / p.size.max(1) as f64 * 100.0;
            let came = div()
                .layer("language came")
                .h(3)
                .style("width", format!("{:.0}%", share.min(100.0)))
                .bg(palette::TEAL);
            let bar = div().self_stretch().flex_row().h(3).bg(palette::LINE).child(came);
            let name = div()
                .flex_1()
                .flex_col()
                .gap(7)
                .style("min-width", "0")
                .child(div().font_size(14).text(p.name.clone()))
                .child(bar);
            let (got, n) = (megabytes(p.got).to_string(), megabytes(p.size).to_string());
            row.child(name)
                .child(number(fill("voice.coming", &[("got", &got), ("n", &n)])))
                .child(off(Icon::Close, word("voice.stop_download").to_string()))
        }
        State::Failed => {
            let said = div().shrink_0().font_size(13).color(palette::AMBER);
            let again = SheetAct::VoiceAdd(p.id.clone());
            let again = button("btn again", word("voice.again"), again, Tone::Plain, Size::Row);
            row.child(name)
                .child(said.text(word("voice.not_downloaded")))
                .child(again)
                .child(remove())
        }
        _ => row.child(name).child(number(size(p.size))).child(remove()),
    }
}

/// The languages to add that match what is typed.
fn finder(props: &SheetProps, v: &View) -> Element {
    // In a row, words that are given no width show none.
    let words = input_el(Focus::Setting)
        .flex_1()
        .style("min-width", "0")
        .placeholder(word("voice.find"))
        .text(props.setting_text.to_string())
        .font_size(13);
    let field = div()
        .layer("setting value")
        .aria_label(word("voice.find"))
        .flex_1()
        .style("min-width", "0")
        .h(34)
        .flex_row()
        .items_center()
        .pad(0, 10)
        .bg(palette::SURFACE)
        .border(palette::BLUE_BORDER)
        .font_size(13)
        .child(words);
    let close = icon_only("close languages", Icon::Close, word("act.close"));
    let found = v.find(props.setting_text);
    let none = found.is_empty().then(|| {
        div().pad(12, 12).font_size(14).color(palette::MUTED).text(word("voice.no_match"))
    });
    let rows = found.into_iter().map(|p| {
        div()
            .layer(format!("add {}", p.id))
            .on_click(SheetAct::VoiceAdd(p.id.clone()))
            .self_stretch()
            .shrink_0()
            .flex_row()
            .items_center()
            .gap(10)
            .pad(12, 12)
            .child(div().flex_1().style("min-width", "0").font_size(15).text(p.name.clone()))
            .child(number(size(p.size)))
    });
    let rows = div()
        .layer("languages found")
        .self_stretch()
        .flex_col()
        .style("max-height", "300px")
        .style("overflow-y", "auto")
        .children(rows)
        .children(none);
    let panel = div()
        .layer("find a language")
        .self_stretch()
        .flex_col()
        .bg(palette::SURFACE)
        .border(palette::LINE_HOVER)
        .panel_corners()
        .child(
            div()
                .self_stretch()
                .flex_row()
                .items_center()
                .gap(8)
                .pad(8, 8)
                .border_bottom(palette::LINE)
                .child(field)
                .child(close.on_click(SheetAct::DropSetting)),
        )
        .child(rows);
    div().self_stretch().flex_col().style("padding-top", "12px").child(panel)
}
