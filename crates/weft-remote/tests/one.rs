//! One `weft remote` runs for a machine: a second, started by hand, is refused
//! and takes nothing from the first.

mod common;

use common::{Fake, Harness};

#[test]
fn a_second_is_refused_and_the_first_still_answers() {
    let (service, login) = (Fake::start(), Fake::start());
    let mut h = Harness::until_at("one", |_| {}, "on", &service.url, &login.url);
    let settings = weft_remote::run::Settings {
        weft: h.dir.clone(),
        socket: h.socket.clone(),
        account: weft_remote::account::Account::at(&service.url, &login.url),
        key: common::fab7().verifying_key(),
        names: |_| weft_remote::names::Lookup::Found,
    };
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || ended.send(weft_remote::run::serve(settings)));
    let refused = end.recv_timeout(std::time::Duration::from_secs(5)).expect("it still runs");
    assert!(refused.unwrap_err().to_string().contains("already running"));

    // The person's act still reaches the first: a device they allow is let in.
    h.allowed("d_1");
}

/// The daemon of a test would start the test's own program in place of `weft`.
#[test]
fn a_tests_daemon_starts_no_program_for_it() {
    assert!(weftd::outside::machine_in_a_test(None).remote().is_err());
}
