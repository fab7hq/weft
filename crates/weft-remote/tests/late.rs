//! remote.md §7: a tunnel whose name its provider has not published yet is
//! told to nobody, and a second is opened beside it, whose name is.

mod common;

use std::time::{Duration, Instant};

use common::{ADAPTER, Fake, Harness};

/// Each start gives an address of its own; the first's name is never there.
const EACH_ITS_OWN: &str = r#"#!/bin/sh
n=1; while ! mkdir "$0.$n" 2> /dev/null; do n=$((n + 1)); done
echo $$ > "$0.$n/pid"; echo "$*" > "$0.args"
name=late-$n; [ $n -gt 1 ] && name=there-$n
echo "|  https://$name.trycloudflare.com  |" >&2
exec sleep 600
"#;

#[test]
fn a_late_name_is_told_to_nobody_and_a_second_tunnel_takes_its_place() {
    let service = Fake::start();
    service.route("PUT", "/api/machine/address", &[(204, "")]);
    let mut h = Harness::until_at(
        "late",
        |dir| {
            std::fs::write(dir.join("cloudflared"), EACH_ITS_OWN).unwrap();
            let adapter = format!("{ADAPTER}new_address = true\n");
            std::fs::write(dir.join("tools/cloudflared.toml"), adapter).unwrap();
        },
        "on",
        &service.url,
        "http://127.0.0.1:9",
    );
    let runs = |n: u32| {
        let pid = std::fs::read_to_string(h.dir.join(format!("cloudflared.{n}/pid"))).ok()?;
        let ps = std::process::Command::new("kill").args(["-0", pid.trim()]).output();
        Some(ps.unwrap().status.success())
    };
    let until = Instant::now() + weft_remote::health::NAME_LATE + Duration::from_secs(15);
    let there = |v: &serde_json::Value| v["address"] == "https://there-2.trycloudflare.com";
    let mut said = Vec::new();
    while !said.iter().any(there) {
        assert!(Instant::now() < until, "the second takes its place: {said:?}");
        said.extend(h.app.views(Duration::from_millis(500)));
    }
    let late = said.iter().find(|v| v["tunnel"] == "late").expect("it says what it waits for");
    assert!(late["late_since"].as_i64().is_some_and(|t| t > 0), "{late}");
    assert_eq!(late["tunnel_title"], "Cloudflare Tunnel");
    let last = said.last().unwrap();
    assert!(last["tunnel"] == "up" && last["late_since"].is_null(), "{last}");
    while service.requests("PUT", "/api/machine/address").is_empty() || runs(1) != Some(false) {
        assert!(Instant::now() < until, "it is told, and the first is ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    let told = service.requests("PUT", "/api/machine/address");
    assert!(told.iter().all(|r| r.text().contains("https://there-2.")), "{told:?}");
    assert_eq!((runs(2), runs(3)), (Some(true), None), "one is left, and no third was asked for");
}
