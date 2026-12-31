//! The daemon's own requests.

use super::*;

/// RingFrame's update installs a fab7 release's harness files: a harness
/// set up after it runs the new files' commands, not those the project
/// opened with.
#[test]
fn a_harness_set_up_after_ringframe_s_update_runs_the_release_s_harness_file() {
    let tmp = tempfile::tempdir().unwrap();
    let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
    let files = weft_dir.join("harnesses");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let fixture = include_str!("../../../weft-core/tests/fixtures/harnesses/antigravity.toml");
    let install = |word: &str| {
        let line = fixture.lines().find(|l| l.starts_with("install = ")).unwrap();
        fixture.replace(line, &format!("install = [\"plugin\", \"install\", \"{word}\"]"))
    };
    std::fs::write(files.join("antigravity.toml"), install("OLD")).unwrap();
    let world = crate::outside::Fixed::new()
        .answers("agy", &["plugin", "list"], 0, "[]")
        .with_sync(Ok(()))
        .sync_installs(&files.join("antigravity.toml"), &install("NEW"))
        .shared();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg);
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, None, world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stream = UnixStream::connect(&sock).unwrap();
    let mut reader = Lines::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut call = |id: u64, call: Call| {
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
    };
    call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
    let path = proj_dir.display().to_string();
    call(2, Call::Open { path, rows: 24, cols: 80, raw: true });
    while !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })) | Ok(None) | Err(_)) {}
    let run = |harness: &str| Call::Setup {
        act: "run".into(),
        harness: harness.into(),
        path: String::new(),
        account: String::new(),
        light: false,
    };
    call(3, run("ringframe"));
    while !matches!(reader.next(), Ok(Some(Line::Result { id: 3, .. })) | Ok(None) | Err(_)) {}
    call(4, run("antigravity"));
    let mut ran = String::new();
    while std::time::Instant::now() < deadline {
        match reader.next() {
            Ok(Some(Line::Event(Out::Setup { view }))) => ran.push_str(&view.to_string()),
            Ok(Some(Line::Result { id: 4, .. })) | Ok(None) => break,
            _ => {}
        }
    }
    assert!(ran.contains("install NEW"), "the release's install ran: {ran}");
    assert!(!ran.contains("install OLD"), "not the one the project opened with: {ran}");
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}

/// An app's plugin is the machine's: two setups of it asked at once run
/// its install once, the second finding it in place when its turn comes,
/// and what was done is told to every open project, asked or not.
#[test]
fn two_setups_asked_at_once_install_once_and_every_project_is_told() {
    let tmp = tempfile::tempdir().unwrap();
    let weft_dir = tmp.path().join("weft");
    let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
    for dir in [&weft_dir, &one, &two] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let files = weft_dir.join("harnesses");
    std::fs::create_dir_all(&files).unwrap();
    let agy = include_str!("../../../weft-core/tests/fixtures/harnesses/antigravity.toml");
    std::fs::write(files.join("antigravity.toml"), agy).unwrap();
    let installed = r#"[{"name": "rf", "version": "0.8.1", "enabled": true}]"#;
    let world = crate::outside::Fixed::new()
        .becomes(
            "agy",
            (&["plugin", "install"], std::time::Duration::from_millis(300)),
            &["plugin", "list"],
            installed,
        )
        .answers("agy", &["plugin", "list"], 0, "[]")
        .with_release(Err("no release in this world".into()));
    let calls = world.calls();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg);
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, None, world.shared());
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let open = |dir: &Path| {
        let stream = UnixStream::connect(&sock).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        for (id, call) in [
            (1, Call::Hello { client: "test".into(), protocol: PROTOCOL }),
            (2, Call::Open { path: dir.display().to_string(), rows: 24, cols: 80, raw: true }),
        ] {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        }
        while std::time::Instant::now() < deadline
            && !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })))
        {}
        {}
        (reader, writer)
    };
    let (mut asking, mut writer) = open(&one);
    let (mut other, _kept) = open(&two);
    for id in [3, 4] {
        let call = Call::Setup {
            act: "run".into(),
            harness: "antigravity".into(),
            path: String::new(),
            account: String::new(),
            light: false,
        };
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
    }
    let mut answered = 0;
    while answered < 2 && std::time::Instant::now() < deadline {
        if let Ok(Some(Line::Result { id: 3 | 4, .. })) = asking.next() {
            answered += 1
        }
    }
    assert_eq!(answered, 2, "both asked are answered");
    let installs = |c: &Vec<String>| c.iter().filter(|c| c.contains("plugin install")).count();
    let made = calls.lock().unwrap().clone();
    assert_eq!(installs(&made), 1, "{made:?}");
    let mut told = false;
    while !told && std::time::Instant::now() < deadline {
        if let Ok(Some(Line::Event(Out::Setup { view }))) = other.next() {
            told = view.to_string().contains("antigravity")
        }
    }
    assert!(told, "the project that did not ask is told");
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}

/// Updates' rows send only acts the daemon knows: RingFrame's row syncs
/// its configuration; Weft's has none, since Weft is the person's to update.
#[test]
fn ringframe_s_row_syncs_and_weft_s_row_has_no_act() {
    let tmp = tempfile::tempdir().unwrap();
    let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
    std::fs::create_dir_all(&weft_dir).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let world = crate::outside::Fixed::new()
        .with_sync(Err("the sync ran".into()))
        .with_release(Err("no release in this world".into()))
        .shared();
    let harnesses = weft_core::harness::fixture::harnesses();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg);
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stream = UnixStream::connect(&sock).unwrap();
    let mut reader = Lines::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut call = |id: u64, call: Call| {
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
    };
    call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
    let path = proj_dir.display().to_string();
    call(2, Call::Open { path, rows: 24, cols: 80, raw: true });
    // A Setup's view goes to the project's clients: one is, once its Open
    // is answered.
    while !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })) | Ok(None) | Err(_)) {}
    let run = |harness: &str| Call::Setup {
        act: "run".into(),
        harness: harness.into(),
        path: String::new(),
        account: String::new(),
        light: false,
    };
    call(3, run("weft"));
    call(4, run("ringframe"));

    // RingFrame's step is answered only once it has ended: after the view
    // that says what the sync came to, and nothing of it after.
    let (mut refused, mut synced, mut answered) = (None, false, None);
    let mut after = 0;
    while std::time::Instant::now() < deadline && (refused.is_none() || answered.is_none()) {
        match reader.next() {
            Ok(Some(Line::Error { id: 3, code, .. })) => refused = Some(code),
            Ok(Some(Line::Result { id: 4, .. })) => answered = Some(synced),
            Ok(Some(Line::Event(Out::Setup { view }))) => {
                if answered.is_some() {
                    after += 1;
                }
                if view["note"].as_str().is_some_and(|n| n.contains("the sync ran")) {
                    synced = true;
                }
            }
            Ok(None) => break,
            _ => {}
        }
    }
    assert_eq!(refused.as_deref(), Some("unknown_harness"), "Weft's row has no act");
    assert!(synced, "RingFrame's row ran its configuration sync");
    assert_eq!(answered, Some(true), "answered once the sync had ended, not when asked");
    assert_eq!(after, 0, "nothing of the step comes after its answer");
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}

/// The machine's name is the system's until set; set, every answer says
/// it, and emptied or set to the system's own again, the file forgets it.
#[test]
fn the_machine_s_name_is_the_system_s_until_set_and_kept_only_while_it_differs() {
    let tmp = tempfile::tempdir().unwrap();
    let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
    std::fs::create_dir_all(&weft_dir).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let world =
        crate::outside::Fixed::new().with_release(Err("no release in this world".into())).shared();
    let harnesses = weft_core::harness::fixture::harnesses();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stream = UnixStream::connect(&sock).unwrap();
    let mut reader = Lines::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut ask = |id: u64, call: Call| {
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        loop {
            match reader.next() {
                Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                Ok(Some(Line::Error { id: got, message, .. })) if got == id => {
                    return Err(message);
                }
                Ok(Some(_)) => {}
                other => panic!("no answer to {id}: {other:?}"),
            }
        }
    };
    let system = crate::machine::system_name();
    let hello = ask(1, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
    assert_eq!(
        (hello["name"].as_str(), hello["system_name"].as_str()),
        (Some(&*system), Some(&*system))
    );
    let path = proj_dir.display().to_string();
    ask(2, Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
    let set = |value: Option<serde_json::Value>| Call::ConfigSet {
        scope: "machine".into(),
        key: vec!["name".into()],
        value,
    };

    let said = ask(3, set(Some(serde_json::json!("  Studio  ")))).unwrap();
    assert_eq!(said["effective"]["name"], "Studio");
    assert!(std::fs::read_to_string(&cfg).unwrap().contains("name = \"Studio\""));
    let hello = ask(4, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
    assert_eq!(hello["name"], "Studio", "{hello}");

    for (id, value) in [(5, serde_json::json!("")), (7, serde_json::json!(system))] {
        ask(id, set(Some(serde_json::json!("Studio")))).unwrap();
        let said = ask(id + 1, set(Some(value))).unwrap();
        assert_eq!(said["effective"]["name"], system.as_str());
        assert!(!std::fs::read_to_string(&cfg).unwrap().contains("name"), "the key went");
    }
    assert!(ask(10, set(Some(serde_json::json!(7)))).is_err(), "a name is words");
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}

/// Updates answers a client with no project open, from Weft's own
/// harness files: what is installed is the machine's, not a project's.
#[test]
fn updates_answers_with_no_project_open() {
    let tmp = tempfile::tempdir().unwrap();
    let weft_dir = tmp.path().join("weft");
    std::fs::create_dir_all(&weft_dir).unwrap();
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let world =
        crate::outside::Fixed::new().with_release(Err("no release in this world".into())).shared();
    let harnesses = weft_core::harness::fixture::harnesses();
    let titles: Vec<String> = harnesses.iter().map(|h| h.title.clone()).collect();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg);
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stream = UnixStream::connect(&sock).unwrap();
    let mut reader = Lines::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut call = |id: u64, call: Call| {
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
    };
    call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
    call(
        2,
        Call::Setup {
            act: "look".into(),
            harness: String::new(),
            path: String::new(),
            account: String::new(),
            light: false,
        },
    );

    let (mut refused, mut rows) = (None, Vec::new());
    while std::time::Instant::now() < deadline && refused.is_none() && rows.is_empty() {
        match reader.next() {
            Ok(Some(Line::Error { id: 2, code, .. })) => refused = Some(code),
            Ok(Some(Line::Event(Out::Setup { view }))) => {
                rows = view["rows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r["title"].as_str().map(str::to_string))
                    .collect();
            }
            Ok(None) => break,
            _ => {}
        }
    }
    assert_eq!(refused, None, "no project is needed");
    assert_eq!(rows, titles, "every harness Weft has a file for");
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}

/// Settings answer a window with no project open: the machine's harness
/// files, its settings, a machine setting changed, and RingFrame's own
/// reads.
#[test]
fn settings_answer_with_no_project_open() {
    let tmp = tempfile::tempdir().unwrap();
    let weft_dir = tmp.path().join("weft");
    std::fs::create_dir_all(&weft_dir).unwrap();
    let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
    std::fs::write(&cfg, "").unwrap();
    let world =
        crate::outside::Fixed::new().with_release(Err("no release in this world".into())).shared();
    let harnesses = weft_core::harness::fixture::harnesses();
    let names: Vec<String> = harnesses.iter().map(|h| h.name.clone()).collect();
    let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
    std::thread::spawn(move || {
        let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stream = UnixStream::connect(&sock).unwrap();
    let mut reader = Lines::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut ask = |id: u64, call: Call| {
        weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        loop {
            match reader.next() {
                Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                Ok(Some(Line::Error { id: got, code, .. })) if got == id => return Err(code),
                Ok(Some(_)) => {}
                other => panic!("no answer to {id}: {other:?}"),
            }
        }
    };
    let hello = ask(1, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
    let said: Vec<&str> =
        hello["harnesses"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert_eq!(said, names, "the machine's harness files");

    let config = ask(2, Call::ConfigGet).unwrap();
    assert_eq!(config["effective"]["turbo"], false);
    let set = Call::ConfigSet {
        scope: "machine".into(),
        key: vec!["turbo".into()],
        value: Some(serde_json::json!(true)),
    };
    let config = ask(3, set).unwrap();
    assert_eq!(config["effective"]["turbo"], true);
    assert!(std::fs::read_to_string(&cfg).unwrap().contains("turbo = true"));

    let read = |what: &str, unit: &str| Call::Read {
        what: what.into(),
        unit: unit.into(),
        pane: None,
        before: None,
        after: None,
        q: None,
    };
    // RingFrame answers, or refuses in its own words: never for want of a project.
    assert_ne!(ask(5, read("rules", "machine")).err().as_deref(), Some("no_project"));
    let _ = UnixStream::connect(&sock).map(|mut s| {
        weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
    });
}
