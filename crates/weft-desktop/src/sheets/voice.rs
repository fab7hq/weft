//! Settings › Voice: what reads the person's speech, the languages this
//! computer reads, and the service that reads it in their place.

use serde_json::json;
use weft_core::voice::{By, Row, Service, State, View, fault_word, megabytes};
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{Segment, group, link, segments};
use crate::action::{Focus, SheetAct};
use crate::gpui::{Element, div, input_el, palette};
use crate::icons::Icon;
use crate::ui::{Size, Tone, button, icon_only};

fn key(of: &str) -> Vec<String> {
    ["voice", of].map(String::from).to_vec()
}

pub(super) fn render(props: &SheetProps) -> Element {
    let page = div().layer("voice settings").self_stretch().flex_col();
    let Some(v) = props.links().find_map(|c| c.voice.as_ref()) else { return page };
    let page = page.child(read_by(v));
    match v.by {
        By::Computer => languages(props, v, page),
        By::Service => service(props, &v.service, page),
    }
}

/// What reads it, and where the person's voice goes with that.
fn read_by(v: &View) -> Element {
    let choice = |by: By, id: &str, name| Segment {
        layer: format!("voice by {id}"),
        name: word(name),
        on: v.by == by,
        act: SheetAct::Choose { key: key("by"), value: Some(json!(by)) }.into(),
    };
    let both = [
        choice(By::Computer, "computer", "voice.computer"),
        choice(By::Service, "service", "voice.a_service"),
    ];
    let (said, ink) = match v.by {
        By::Computer => (word("voice.stays").to_string(), palette::MUTED),
        By::Service => (fill("voice.sent_to", &[("host", &v.service.host)]), palette::AMBER),
    };
    let label = div()
        .flex_1()
        .flex_col()
        .gap(2)
        .style("min-width", "0")
        .child(div().font_size(14).text(word("voice.read_by")))
        .child(div().layer("where voice goes").font_size(12).color(ink).text(said));
    row("setting Voice by").child(label).child(segments(word("voice.read_by"), both))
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

fn languages(props: &SheetProps, v: &View, page: Element) -> Element {
    let finds = props.setting_editing == Some(&key("find"));
    let add = link("add language", SheetAct::EditSetting(key("find")), word("voice.add"));
    page.child(group(word("voice.languages"), (!finds).then_some(add)))
        .children(v.added().map(language))
        .children(finds.then(|| finder(props, v)))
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
    let field = typed(props).aria_label(word("voice.find"));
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

fn typed(props: &SheetProps) -> Element {
    field(palette::BLUE_BORDER)
        .layer("setting value")
        .child(input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(13))
}

fn field(line: &str) -> Element {
    div()
        .flex_1()
        .style("min-width", "0")
        .h(34)
        .flex_row()
        .items_center()
        .pad(0, 10)
        .bg(palette::SURFACE)
        .border(line)
        .font_size(13)
}

fn service(props: &SheetProps, s: &Service, page: Element) -> Element {
    let named = |of: &str, name: &'static str| {
        let label = div().w(110).shrink_0().font_size(14).text(word(name));
        row(format!("voice {of}")).child(label)
    };
    let set = |of: &str, name, now: &str| {
        let field = match props.setting_editing == Some(&key(of)) {
            true => typed(props),
            false => field(palette::LINE_HOVER)
                .layer(format!("voice {of} field"))
                .role("textbox")
                .aria_label(word(name))
                .on_click(SheetAct::EditSetting(key(of)))
                .style("white-space", "nowrap")
                .style("overflow", "hidden")
                .text(now.to_string()),
        };
        named(of, name).child(field.font_mono())
    };
    let replace = |says| link("type key", SheetAct::EditSetting(key("key")), word(says));
    let spoken = named("key", "voice.key");
    let spoken = match (props.setting_editing == Some(&key("key")), s.key) {
        (true, _) => spoken.child(typed(props).font_mono()),
        (false, true) => {
            let bin = icon_only("remove key", Icon::Bin, word("voice.key_remove"));
            let saved = div().flex_1().font_size(14).color(palette::DIM);
            spoken
                .child(saved.text(word("voice.key_saved")))
                .child(replace("voice.key_replace"))
                .child(bin.on_click(SheetAct::VoiceNoKey))
        }
        (false, false) => spoken.child(div().flex_1()).child(replace("voice.key_add")),
    };
    let (said, ink) = match s.test.as_deref() {
        None => ("", palette::TEXT),
        Some("testing") => (word("voice.testing"), palette::MUTED),
        Some("works") => (word("voice.works"), palette::TEAL),
        Some(code) => (fault_word(code), palette::AMBER),
    };
    let test = button("btn Test", word("voice.test"), SheetAct::VoiceTest, Tone::Plain, Size::Row);
    page.child(group(word("voice.service"), None))
        .child(set("address", "voice.address", &s.address))
        .child(set("model", "voice.model", &s.model))
        .child(spoken)
        .child(
            div()
                .layer("voice test")
                .self_stretch()
                .flex_row()
                .items_center()
                .gap(12)
                .pad(10, 0)
                .child(div().layer("voice tested").flex_1().font_size(14).color(ink).text(said))
                .child(test),
        )
}
