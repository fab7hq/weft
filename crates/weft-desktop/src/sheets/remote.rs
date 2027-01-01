//! Remote: everything `weft remote` says it is, and the acts it takes.

use serde_json::Value;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{SheetAct, WindowAct};
use crate::gpui::{Element, div, edge_bar, palette};
use crate::ui::{
    Size, Tone, button, close_button, copy_button, list_row, note, row_list, section_label, sheet,
    sheet_body, sheet_foot, sheet_head,
};

/// How long ago `millis` was, said plainly.
pub(super) fn ago(millis: i64, now: i64) -> String {
    let minutes = (now - millis).max(0) / 60_000;
    match minutes {
        0 => word("desktop.ago.now").to_string(),
        1..=59 => fill("desktop.ago.minutes", &[("n", &minutes.to_string())]),
        60..=2879 => fill("desktop.ago.hours", &[("n", &(minutes / 60).to_string())]),
        _ => fill("desktop.ago.days", &[("n", &(minutes / 1440).to_string())]),
    }
}

/// A string field of a JSON object, or empty.
fn s_of(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A device as the view lists it: what it says, and nothing it does not.
fn device_row(d: &Value) -> Option<Element> {
    let id = d["id"].as_str()?;
    let name = d["name"].as_str().unwrap_or(id);
    let mut said = Vec::new();
    if let Some(login) = d["login"].as_str() {
        said.push(login.to_string());
    }
    if let Some(at) = d["last_seen"].as_i64() {
        said.push(fill("desktop.remote.seen", &[("when", &ago(at, now()))]));
    }
    Some(
        list_row()
            .layer(format!("device row {name}"))
            .gap(12)
            .pad(12, 16)
            .child(div().flex_1().font_weight(600).font_size(14).text(name))
            .child(div().font_size(13).color(palette::MUTED).text(said.join(" · ")))
            .child(button(
                format!("btn Remove {id}"),
                word("web.machines.remove"),
                SheetAct::AskRemoveDevice { device: id.to_string(), name: name.to_string() },
                Tone::Quiet,
                Size::Row,
            )),
    )
}

/// A tunnel's installation guide, opened in the browser: `id` names its layer.
fn guide_link(id: &str, url: &str, shown: &str) -> Element {
    div()
        .layer(format!("guide {id}"))
        .font_size(13)
        .color(palette::BLUE_BORDER)
        .on_click(SheetAct::OpenGuide(url.to_string()))
        .text(shown)
}

/// What the tunnel's program last said before it gave an address, under
/// its name, word for word.
fn tunnel_why(title: &str, said: &str) -> Element {
    div()
        .layer("tunnel_why")
        .self_stretch()
        .flex_col()
        .gap(6)
        .pad(10, 14)
        .bg(palette::AMBER_BG)
        .border(palette::AMBER_BORDER)
        .child(
            div()
                .font_mono()
                .font_size(11)
                .font_weight(600)
                .color(palette::AMBER)
                .text(fill("desktop.remote.tunnel_said", &[("tunnel", &title.to_uppercase())])),
        )
        .child(div().font_mono().font_size(12).color(palette::AMBER).text(said))
}

/// Remote turning on: the dot, its words and the tunnel, the time so far,
/// the bar, and its steps.
fn turning_on(p: &crate::waiting::Progress, tunnel: &str) -> Element {
    let now = std::time::Instant::now();
    let head = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .child(crate::waiting::dot())
        .child(div().font_weight(600).font_size(15).text(word("wait.turning_on_remote")))
        .child(div().font_size(13).color(palette::MUTED).text(tunnel))
        .child(div().flex_1())
        .child(
            div()
                .layer("working time")
                .font_mono()
                .font_size(12)
                .color(palette::DIM)
                .text(crate::waiting::elapsed(p.since, now)),
        );
    div()
        .layer("remote turning on")
        .self_stretch()
        .flex_col()
        .gap(10)
        .child(head)
        .child(crate::waiting::share_bar(p.job.share))
        .child(crate::waiting::steps(p, now, false))
}

/// What Remote's page says and offers where Remote stands now.
struct Stage {
    /// How it stands, beside the title, and its colour.
    aside: (String, &'static str),
    body: Vec<Element>,
    left: Vec<Element>,
    right: Vec<Element>,
}

/// Remote's page, from what `weft remote` last said.
pub(super) fn render(props: &SheetProps) -> Element {
    let said = props.links().find_map(|c| c.remote.as_ref());
    // No view from a daemon that answered: Remote is not running. From none
    // yet, nothing is known.
    let heard = props.links().any(|c| c.is_connected());
    let view = said.unwrap_or(&Value::Null);
    let state = view["state"].as_str().unwrap_or(if heard { "off" } else { "" });
    let stage = match state {
        "off" => off(),
        "choose" => choose(props, view),
        "not_installed" => not_installed(view),
        "signing_in" => signing_in(props, view),
        "signed_out" => signed_out(view),
        "on" => on(props, view),
        "" => Stage {
            aside: (word("web.link.connecting").to_string(), palette::MUTED),
            body: Vec::new(),
            left: Vec::new(),
            right: vec![close_button()],
        },
        // What the daemon says while `weft remote` starts, or anything newer.
        _ => Stage {
            aside: (word("desktop.remote.starting").to_string(), palette::MUTED),
            body: Vec::new(),
            left: vec![turn_off()],
            right: vec![close_button()],
        },
    };
    let failed = s_of(view, "failed");
    let body = sheet_body()
        .children(under_way(props, view))
        .children(stage.body)
        .children((!failed.is_empty()).then(|| note(failed, palette::AMBER)))
        .children((state != "on").then(|| tunnel_said(view)).flatten());
    sheet(
        "sheet Remote",
        sheet_head(word("desktop.menu.remote_title"), Some(stage.aside)),
        body,
        sheet_foot(stage.left, stage.right),
    )
}

/// What Remote is asked and still at, over the rest: asked of `weft remote`,
/// said at once until what it says moves; then turning on, as the machine says
/// it goes: its steps, each with its time, and the bar filled by the share
/// done. Failed, why, until asked again.
fn under_way(props: &SheetProps, view: &Value) -> Vec<Element> {
    let job = props.machine_job("remote", None);
    let runs = job.filter(|p| p.running());
    let asked = (props.remote_asked && runs.is_none()).then(|| {
        crate::waiting::busy_line(word("wait.asking"), palette::MUTED).layer("remote asked")
    });
    let goes = match runs {
        Some(p) => {
            let titles = [&view["tunnel_title"], &view["tunnel"]["title"]];
            let named = titles.iter().filter_map(|t| t.as_str()).find(|t| !t.is_empty());
            Some(turning_on(p, named.unwrap_or_default()))
        }
        None => job
            .and_then(crate::waiting::Progress::failure)
            .map(|why| crate::waiting::failed(why, None).layer("remote failed")),
    };
    asked.into_iter().chain(goes).collect()
}

/// Why the tunnel gives no address, if its program said something.
fn tunnel_said(view: &Value) -> Option<Element> {
    let why = s_of(view, "tunnel_why");
    (!why.is_empty()).then(|| tunnel_why(&s_of(view, "tunnel_title"), &why))
}

fn turn_off() -> Element {
    button(
        "btn Turn off",
        word("desktop.remote.turn_off"),
        SheetAct::RemoteOff,
        Tone::Quiet,
        Size::Sheet,
    )
}

/// Beside Turn off, while weft remote says there is another tunnel to use.
fn change_tunnel(view: &Value) -> Option<Element> {
    (view["can_change_tunnel"] == true).then(|| {
        button(
            "btn Change tunnel",
            word("desktop.remote.change_tunnel"),
            SheetAct::RemoteChangeTunnel,
            Tone::Plain,
            Size::Sheet,
        )
    })
}

/// The button that goes on, in a page's foot.
fn go_on(layer: &str, key: &str, act: SheetAct) -> Element {
    button(layer, word(key), act, Tone::Primary, Size::Sheet)
}

fn off() -> Stage {
    Stage {
        aside: (word("desktop.remote.off").to_string(), palette::MUTED),
        body: vec![note(word("desktop.remote.off_what"), palette::MUTED)],
        left: vec![go_on("btn Turn on", "desktop.remote.turn_on", SheetAct::RemoteOn)],
        right: vec![close_button()],
    }
}

/// The tunnels to choose from: the one picked, else the one chosen until now,
/// else the first.
fn choose(props: &SheetProps, view: &Value) -> Stage {
    let tunnels = view["tunnels"].as_array().map(Vec::as_slice).unwrap_or_default();
    let first = tunnels.first().and_then(|t| t["id"].as_str());
    let picked = props.remote_pick.or(view["chosen"].as_str()).or(first);
    let rows = tunnels.iter().filter_map(|t| tunnel_row(t, picked)).collect();
    Stage {
        aside: (word("desktop.remote.choose").to_string(), palette::MUTED),
        body: vec![note(word("desktop.remote.choose_what"), palette::MUTED), row_list(rows)],
        left: vec![go_on("btn Check", "desktop.remote.check", SheetAct::RemoteUse)],
        right: vec![close_button()],
    }
}

/// A tunnel to choose, with its guide.
fn tunnel_row(t: &Value, picked: Option<&str>) -> Option<Element> {
    let (id, title) = (t["id"].as_str()?, t["title"].as_str()?);
    let on = picked == Some(id);
    let mut name = div().flex_1().flex_col().gap(2).child(
        div()
            .font_size(14)
            .font_weight(if on { 600 } else { 400 })
            .color(if on { palette::BLUE_BORDER } else { palette::TEXT })
            .text(title),
    );
    if let Some(note) = t["note"].as_str() {
        name = name.child(div().font_size(12).color(palette::MUTED).text(note));
    }
    let mut row = list_row()
        .layer(format!("tunnel {title}"))
        .gap(12)
        .pad(12, 16)
        .items_center()
        .on_click(SheetAct::RemotePick(id.to_string()))
        .child(name);
    if let Some(url) = t["guide"].as_str() {
        row = row.child(guide_link(id, url, word("desktop.remote.guide")));
    }
    if on {
        row = row.bg(palette::SELECTED_BG).child(edge_bar("left", 3, palette::BLUE_BORDER));
    }
    Some(row)
}

/// The tunnel's program is not on this machine: what it is, and its guide.
fn not_installed(view: &Value) -> Stage {
    let tunnel = &view["tunnel"];
    let (id, program) = (s_of(tunnel, "id"), s_of(tunnel, "program"));
    let title = tunnel["title"].as_str().unwrap_or(&program).to_string();
    let missing = div()
        .layer("not found")
        .self_stretch()
        .flex_col()
        .gap(6)
        .pad(10, 14)
        .bg(palette::AMBER_BG)
        .border(palette::AMBER_BORDER)
        .color(palette::AMBER)
        .font_size(13)
        .child(div().text(fill(
            "desktop.remote.not_found_what",
            &[("title", &title), ("program", &program)],
        )))
        .child(div().text(word("desktop.remote.not_found_then")));
    let guide = tunnel["guide"]
        .as_str()
        .map(|url| guide_link(&id, url, &format!("{} {}", word("desktop.remote.guide"), url)));
    let check = go_on("btn Check", "desktop.remote.check", SheetAct::RemoteLook);
    Stage {
        aside: (word("desktop.remote.not_found").to_string(), palette::AMBER),
        body: std::iter::once(missing).chain(guide).collect(),
        left: std::iter::once(check).chain(change_tunnel(view)).collect(),
        right: vec![turn_off(), close_button()],
    }
}

/// The code to type where the person signs in.
fn signing_in(props: &SheetProps, view: &Value) -> Stage {
    let code = s_of(view, "code");
    let code = div()
        .layer("sign-in code")
        .flex_row()
        .items_center()
        .gap(12)
        .pad(10, 16)
        .font_mono()
        .font_size(22)
        .font_weight(700)
        .bg(palette::SELECTED_BG)
        .border(palette::BLUE_BORDER)
        .child(div().text(code.clone()))
        .child(copy_button(&code, props.copied));
    let enter = fill("desktop.remote.enter_code", &[("url", &s_of(view, "url"))]);
    let cancel =
        button("btn Cancel", word("act.cancel"), SheetAct::RemoteCancel, Tone::Plain, Size::Sheet);
    Stage {
        aside: (word("desktop.remote.signing_in").to_string(), palette::AMBER),
        body: vec![note(enter, palette::TEXT), code],
        left: vec![cancel],
        right: vec![close_button()],
    }
}

fn signed_out(view: &Value) -> Stage {
    let right = [Some(turn_off()), change_tunnel(view), Some(close_button())];
    Stage {
        aside: (word("desktop.remote.signed_out").to_string(), palette::MUTED),
        body: vec![note(word("desktop.remote.signed_out_what"), palette::MUTED)],
        left: vec![go_on("btn Sign in", "desktop.remote.sign_in", SheetAct::RemoteSignIn)],
        right: right.into_iter().flatten().collect(),
    }
}

/// Remote is on: where it opens, its tunnel, and the devices paired with it.
fn on(props: &SheetProps, view: &Value) -> Stage {
    let s = |k: &str| s_of(view, k);
    let up = s("tunnel") == "up";
    let tunnel = if s("tunnel") == "late" {
        let late = fill("desktop.remote.tunnel_late", &[("tunnel", &s("tunnel_title"))]);
        note(late, palette::TEXT)
    } else {
        let tunnel = if up {
            fill("desktop.remote.tunnel_up", &[("address", &s("address"))])
        } else {
            word("desktop.remote.tunnel_starting").to_string()
        };
        div().font_mono().font_size(12).color(palette::MUTED).text(tunnel)
    };
    let mut body = vec![
        note(
            fill(
                "desktop.remote.open_at",
                &[("site", weft_core::site::name()), ("login", &s("login"))],
            ),
            palette::TEXT,
        ),
        tunnel,
    ];
    body.extend(tunnel_said(view));
    if !s("note").is_empty() {
        body.push(note(s("note"), palette::MUTED));
    }
    if !props.links().any(|c| c.start_at_login) {
        body.push(login_warning());
    }
    let devices: Vec<Element> =
        view["devices"].as_array().into_iter().flatten().filter_map(device_row).collect();
    body.push(section_label(word("desktop.remote.devices")));
    body.push(match devices.is_empty() {
        true => note(word("desktop.remote.no_devices"), palette::MUTED),
        false => row_list(devices),
    });
    Stage {
        aside: match up {
            true => (word("desktop.remote.on").to_string(), palette::TEAL),
            false => (word("desktop.remote.starting").to_string(), palette::AMBER),
        },
        body,
        left: std::iter::once(turn_off()).chain(change_tunnel(view)).collect(),
        right: vec![close_button()],
    }
}

/// Weft does not start at login, so neither does Remote; and the button that
/// makes it.
fn login_warning() -> Element {
    div()
        .layer("start at login warning")
        .self_stretch()
        .flex_row()
        .gap(8)
        .pad(10, 14)
        .items_center()
        .bg(palette::AMBER_BG)
        .border(palette::AMBER_BORDER)
        .color(palette::AMBER)
        .font_size(13)
        .child(div().text("■"))
        .child(div().flex_1().text(word("desktop.remote.login_off")))
        .child(button(
            "btn Turn on Start at login",
            word("desktop.remote.login_on"),
            WindowAct::ToggleStartAtLogin,
            Tone::Warn,
            Size::Row,
        ))
}
