//! A machine removed from the account on the web (D1.6) joins again: when the
//! service says it is not on an account, weft remote forgets its place and
//! signs in, as a machine that never joined does (W → R shows the code).

mod common;

use std::time::Duration;

use common::{Fake, Harness};
use serde_json::json;

#[test]
fn a_machine_removed_from_the_account_signs_in_again() {
    let service = Fake::start();
    service.route(
        "PUT",
        "/api/machine/address",
        &[(401, r#"{"code":"unknown_machine","message":"This machine is not on an account."}"#)],
    );
    let login = Fake::start();
    login.route(
        "POST",
        "/login/device/code",
        &[(200, r#"{"device_code":"dev-1","user_code":"AB-CD","verification_uri":"https://github.com/login/device","interval":5}"#)],
    );
    login.route(
        "POST",
        "/login/oauth/access_token",
        &[(200, r#"{"error":"authorization_pending"}"#)],
    );
    let mut h = Harness::until_at("left", |_| {}, "on", &service.url, &login.url);
    let view = h.app.wait_view(|v| v["code"] == "AB-CD");
    assert!(view["login"].is_null(), "no longer on octo's account: {view}");
    assert!(!h.dir.join("remote/machine.toml").exists(), "its old place is forgotten");
    assert_eq!(service.requests("PUT", "/api/machine/address").len(), 1);
}

/// Cancelled, a sign-in ends some seconds later: what it says then is not of
/// the one the person began since.
#[test]
fn a_sign_in_after_a_cancelled_one_keeps_its_code() {
    let service = Fake::start();
    service.route("PUT", "/api/machine/address", &[(401, r#"{"code":"unknown_machine"}"#)]);
    let login = Fake::start();
    let code = |c: &str| {
        format!(r#"{{"device_code":"{c}","user_code":"{c}","verification_uri":"x","interval":2}}"#)
    };
    login.route("POST", "/login/device/code", &[(200, &code("FIRST")), (200, &code("SECOND"))]);
    let pending = r#"{"error":"authorization_pending"}"#;
    login.route("POST", "/login/oauth/access_token", &[(200, pending)]);
    let mut h = Harness::until_at("again", |_| {}, "on", &service.url, &login.url);
    h.app.wait_view(|v| v["code"] == "FIRST");
    h.app.act(json!({"act": "cancel"}));
    h.app.wait_view(|v| v["code"].is_null());
    h.app.act(json!({"act": "sign_in"}));
    h.app.wait_view(|v| v["code"] == "SECOND");
    let later = h.app.views(Duration::from_secs(4));
    assert!(later.iter().all(|v| v["code"] == "SECOND"), "{later:?}");
}
