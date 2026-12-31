//! A Weft opened before any installer ran (the app from Homebrew, say) sets
//! up its home from the newest fab7 release whose files it reads. With no network and
//! nothing installed it uses the copy that came with it, recorded as that; a
//! home it runs with is left alone, and a home it cannot run with is never
//! overwritten by that copy.

use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use weft::protocol::{self, Call, Line, Lines, PROTOCOL};

/// A release as it is installed: `weft`, with fab7's files in `fab7/` beside
/// it (inside Weft.app, in its Resources), recording the fab7 release they
/// came from.
fn installed(dir: &Path) -> std::path::PathBuf {
    let (programs, fab7) = if cfg!(target_os = "macos") {
        let app = dir.join("Weft.app/Contents");
        (app.join("MacOS"), app.join("Resources/fab7"))
    } else {
        (dir.to_path_buf(), dir.join("fab7"))
    };
    std::fs::create_dir_all(&programs).unwrap();
    let weft = programs.join("weft");
    // A copy, not a link: Weft finds what came with it beside its own file.
    std::fs::copy(env!("CARGO_BIN_EXE_weft"), &weft).unwrap();
    let config =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/ringframe/tests/fixtures/config");
    copy(&config, &fab7.join("ringframe/config"));
    for (folder, file) in [
        ("weft/harnesses", "claude-code.toml"),
        ("weft/tools", "cloudflared.toml"),
        ("weft/steps", "steps.toml"),
    ] {
        std::fs::create_dir_all(fab7.join(folder)).unwrap();
        std::fs::write(fab7.join(folder).join(file), "# shipped\n").unwrap();
    }
    let parts: String = weftd::fab7::SCHEMAS
        .iter()
        .map(|(name, _, schema)| format!("\"weft/{name}\" = \"{schema}\"\n"))
        .collect();
    std::fs::write(
        fab7.join("ringframe/bundle.toml"),
        format!("schema = \"ringframe.bundle/3\"\n[parts]\n{parts}"),
    )
    .unwrap();
    std::fs::write(fab7.join(".revision"), "v0.8.3\n").unwrap();
    weft
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// `weft --serve` in this home, with fab7's releases out of reach, until it
/// answers a first call, which it does once its home is prepared; then ended.
/// What it answers to each of `calls` after that.
fn serve(weft: &Path, home: &Path, run: &Path, calls: Vec<Call>) -> Vec<Line> {
    let offline = home.parent().unwrap().join("offline.gitconfig");
    std::fs::write(&offline, "[url \"file:///nowhere/\"]\n\tinsteadOf = https://github.com/\n")
        .unwrap();
    // Every address it asks curl for is written down, and none answers.
    let programs = home.parent().unwrap().join("programs");
    std::fs::create_dir_all(&programs).unwrap();
    std::fs::write(programs.join("curl"), "#!/bin/sh\necho \"$*\" >> \"$0.asked\"\nexit 7\n")
        .unwrap();
    std::fs::set_permissions(
        programs.join("curl"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let path = format!("{}:/usr/bin:/bin", programs.display());
    let mut daemon = Command::new(weft)
        .arg("--serve")
        .env("HOME", home)
        .env("PATH", path)
        // No login shell to read another PATH from.
        .env_remove("SHELL")
        .env("XDG_RUNTIME_DIR", run)
        .env("GIT_CONFIG_GLOBAL", &offline)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(line.contains("listening"), "{line}");
    let mut stream = UnixStream::connect(run.join("weft").join("weft.sock")).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let hello = Call::Hello { client: "test".into(), protocol: PROTOCOL };
    let mut lines = Lines::new(stream.try_clone().unwrap());
    let mut answers = Vec::new();
    for (id, call) in (1..).zip(std::iter::once(hello).chain(calls)) {
        protocol::send(&mut stream, &Line::Call { id, call }.encode()).unwrap();
        answers.push(loop {
            let line = lines.next().unwrap().expect("it answers once prepared");
            if matches!(&line, Line::Result { id: of, .. } | Line::Error { id: of, .. } if *of == id) {
                break line;
            }
        });
    }
    let _ = daemon.kill();
    let _ = daemon.wait();
    answers.split_off(1)
}

#[test]
fn a_first_start_sets_up_its_home_from_what_came_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let weft = installed(&dir.path().join("release"));
    let home = dir.path().join("home");
    let run = std::path::PathBuf::from(format!("/tmp/wsh-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    serve(&weft, &home, &run, vec![]);
    let read = |p: &str| std::fs::read_to_string(home.join(p)).unwrap_or_default();
    let bundled = "bundled v0.8.3\n";
    assert_eq!(read(".fab7/weft/harnesses/claude-code.toml"), "# shipped\n");
    assert_eq!(read(".fab7/weft/tools/cloudflared.toml"), "# shipped\n");
    for dir in [".fab7/rf/config", ".fab7/weft/harnesses", ".fab7/weft/tools", ".fab7/weft/steps"] {
        assert_eq!(read(&format!("{dir}/.revision")), bundled, "{dir}");
    }

    // A home this Weft runs with: nothing is replaced.
    std::fs::write(home.join(".fab7/weft/harnesses/claude-code.toml"), "# edited\n").unwrap();
    serve(&weft, &home, &run, vec![]);
    assert_eq!(read(".fab7/weft/harnesses/claude-code.toml"), "# edited\n");

    // A home of a schema this Weft does not read, with the network out of reach: it
    // waits for the network, and the copy that came with this Weft never overwrites it.
    std::fs::write(home.join(".fab7/weft/harnesses/.schema"), "weft.harnesses/0\n").unwrap();
    serve(&weft, &home, &run, vec![]);
    assert_eq!(read(".fab7/weft/harnesses/claude-code.toml"), "# edited\n");
    assert_eq!(read(".fab7/weft/harnesses/.schema"), "weft.harnesses/0\n");
    let _ = std::fs::remove_dir_all(&run);
}

/// `bin/reinstall-local` puts a checkout's files over a release's, one of
/// whose parts the checkout no longer has: the Weft that starts then runs with
/// them, and puts no release over them.
#[test]
fn a_checkouts_files_are_kept_when_weft_starts() {
    let dir = tempfile::tempdir().unwrap();
    installed(&dir.path().join("release"));
    let bundled = dir.path().join(match cfg!(target_os = "macos") {
        true => "release/Weft.app/Contents/Resources/fab7",
        false => "release/fab7",
    });
    let home = dir.path().join("home");
    let weft = home.join(".fab7/weft");
    for part in ["harnesses", "tools", "steps", "weaves"] {
        std::fs::create_dir_all(weft.join(part)).unwrap();
        std::fs::write(weft.join(part).join("old.toml"), "# a release's\n").unwrap();
        std::fs::write(weft.join(part).join(".revision"), "v0.0.1\n").unwrap();
    }
    // `ringframe init --global --from <config>`, as it records what it copied.
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("ringframe"),
        "#!/bin/sh\nmkdir -p \"$HOME/.fab7/rf\"\ncp -R \"$4\" \"$HOME/.fab7/rf/config\"\n\
         tag=$(cat \"$4/../../.revision\" 2>/dev/null)\n\
         echo \"${tag:+bundled }${tag:-local}\" >\"$HOME/.fab7/rf/config/.revision\"\n",
    )
    .unwrap();
    std::fs::set_permissions(
        bin.join("ringframe"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin/reinstall-local");
    let install = || {
        let _ = std::fs::remove_dir_all(home.join(".fab7/rf"));
        let done = Command::new("sh")
            .arg("-euc")
            .arg("eval \"$(sed -n '/^install_files() {/,/^}/p' \"$1\")\"; install_files \"$2\"")
            .args([Path::new("sh"), &script, &bundled])
            .env("HOME", &home)
            .env("bin_dir", &bin)
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    let read = |p: &str| std::fs::read_to_string(weft.join(p)).unwrap_or_default();

    install();
    assert_eq!(read("harnesses/.revision"), "bundled v0.8.3\n", "a release's own copy");
    assert!(weftd::fab7::runs_with(&home));

    std::fs::remove_file(bundled.join(".revision")).unwrap();
    install();
    assert_eq!(read("harnesses/claude-code.toml"), "# shipped\n");
    assert_eq!(read("harnesses/.revision"), "local\n");
    assert!(!weft.join("weaves/old.toml").exists(), "a part the checkout does not have");
    assert!(weftd::fab7::runs_with(&home));
}

/// Weft 0.8 kept a model of its own, Sense, in Weft's folder. This one starts
/// without it and asks for none of its releases, leaves what it finds there
/// as it is, and refuses what used to change it.
#[test]
fn a_model_an_older_weft_left_is_not_touched_and_none_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let weft = installed(&dir.path().join("release"));
    let home = dir.path().join("home");
    let run = std::path::PathBuf::from(format!("/tmp/wso-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let old = home.join(".fab7/weft/sense");
    let setup = |act: &str, harness: &str| Call::Setup {
        act: act.into(),
        harness: harness.into(),
        path: String::new(),
        account: String::new(),
        light: false,
    };
    let calls =
        || vec![setup("sense", ""), setup("run", "sense"), setup("look", ""), setup("all", "")];
    let code = |line: &Line| match line {
        Line::Error { code, .. } => code.clone(),
        _ => "done".to_string(),
    };
    let refused = ["unknown_act", "unknown_harness", "done", "done"];

    let answers = serve(&weft, &home, &run, calls());
    assert_eq!(answers.iter().map(code).collect::<Vec<_>>(), refused);
    assert!(!old.exists(), "none is made");

    std::fs::create_dir_all(old.join("0.0.2")).unwrap();
    let kept = [("current.json", "not even JSON"), ("0.0.2/model.onnx", "\0\u{1}bytes")];
    for (file, bytes) in kept {
        std::fs::write(old.join(file), bytes).unwrap();
    }
    let answers = serve(&weft, &home, &run, calls());
    assert_eq!(answers.iter().map(code).collect::<Vec<_>>(), refused);
    for command in [&["update", "--sense"][..], &["--sense-gpu-check"], &["setup", "sense"]] {
        let ran = Command::new(&weft).args(command).env("HOME", &home).output().unwrap();
        assert!(!ran.status.success(), "{command:?}");
    }
    for (file, bytes) in kept {
        assert_eq!(std::fs::read_to_string(old.join(file)).unwrap(), bytes, "{file}");
    }
    let count = std::fs::read_dir(&old).unwrap().count();
    assert_eq!(count, 2, "nothing is added to it");
    let asked = std::fs::read_to_string(dir.path().join("programs/curl.asked")).unwrap();
    assert!(asked.contains("releases/latest"), "Weft's own is asked for: {asked}");
    assert!(!asked.contains("sense") && !asked.contains("huggingface"), "{asked}");
}
