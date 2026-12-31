//! The daemon found, and started when none runs.

use super::*;

/// Why a call could not be made.
pub(super) fn not_connected() -> &'static str {
    weft_core::words::word("desktop.not_connected")
}

/// Start or join the daemon when none is listening: `weft --daemon`, which
/// goes through Weft's service when "Start at login" installed it.
pub(super) fn start_server() -> Result<()> {
    let mut cmd = detached(&find_weft_exe()?, &["--daemon"]);
    let mut child = cmd.stdout(std::process::Stdio::piped()).spawn()?;
    let out = child.stdout.take().ok_or_else(|| anyhow!("the session server said nothing"))?;
    let (said, heard) = channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(out), &mut line);
        let _ = said.send(line);
    });
    reaped(child);
    match heard.recv_timeout(Duration::from_secs(5)) {
        Ok(line) if line.contains("listening") => Ok(()),
        _ => Err(anyhow!("the session server did not come up")),
    }
}

/// Wait for a `weft` this app started, off every thread that draws, so it
/// does not linger as a zombie once it ends.
pub(super) fn reaped(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// `weft` run with `args` in a session of its own, so it outlives this app,
/// saying nothing.
pub(super) fn detached(weft: &Path, args: &[&str]) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(weft);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: between fork and exec it makes one system call, takes no lock and
    // allocates nothing.
    unsafe {
        cmd.pre_exec(|| {
            libc_setsid();
            Ok(())
        });
    }
    cmd
}

/// The installed `weft` under `home` when it is another version than this
/// app: `~/.local/bin/weft` links into `~/.fab7/weft/versions/<version>`.
pub fn newer_weft(home: &Path) -> Option<PathBuf> {
    let link = home.join(".local/bin/weft");
    let real = link.canonicalize().ok()?;
    let versions = home.join(".fab7/weft/versions").canonicalize().ok()?;
    let version = real.strip_prefix(&versions).ok()?.components().next()?;
    (version.as_os_str() != env!("CARGO_PKG_VERSION")).then_some(link)
}

/// Open the app `weft` came with, in place of this one.
pub fn open_app_of(weft: &Path) -> Result<()> {
    reaped(detached(weft, &[]).spawn()?);
    Ok(())
}

/// The `weft` beside this app, by its real path: the one of its version.
pub(super) fn own_weft() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let weft = exe.with_file_name("weft");
    weft.is_file().then_some(weft)
}

/// The `weft` this app came with: beside it, else where Weft installs it.
pub fn find_weft_exe() -> Result<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        let sibling = cur.with_file_name("weft");
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for rel in [".local/bin/weft", ".fab7/bin/weft"] {
            let candidate = home.join(rel);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Ok(PathBuf::from("weft"))
}

pub(super) fn libc_setsid() {
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    // SAFETY: it takes nothing and touches no memory of ours.
    unsafe {
        setsid();
    }
}
