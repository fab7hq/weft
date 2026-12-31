//! Where the daemon listens, and what is said to it with no session.

use super::*;

// --- where it listens --------------------------------------------------------
/// Where a project's session listens. One session per project directory.
/// A Unix socket path is length-limited by `sun_path` — 104 bytes on macOS,
/// 108 on Linux — and the limit is on the path, not on the name. A deep
/// `TMPDIR`, which an isolated host environment routinely has, overruns it.
pub(super) const SUN_LEN: usize = 100;

/// Where the daemon listens. One per machine, so one name.
pub fn socket_path() -> PathBuf {
    let base =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    socket_path_in(&base, "weft.sock".to_string())
}

pub(super) fn socket_path_in(base: &Path, name: String) -> PathBuf {
    let chosen = base.join("weft").join(&name);
    if chosen.as_os_str().len() <= SUN_LEN {
        return chosen;
    }
    // Too deep to bind. `/tmp` is the one directory that is always short.
    PathBuf::from("/tmp").join("weft").join(name)
}

/// A socket of one's own, for a test or a probe that starts its own daemon.
///
/// The real one is per machine, which is the point of it — so anything that
/// wants a daemon to itself has to say so rather than quietly taking the
/// machine's and fighting whatever else is running.
///
/// It is alone in a folder of its own, so what a daemon keeps beside its
/// configuration (`projects.json`, receipts) is that daemon's alone: a daemon
/// reopens the projects its folder lists, never another's.
pub fn private_socket(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = format!("{name}-{}-{n}", std::process::id());
    let socket = socket_path_in(&std::env::temp_dir(), format!("{dir}/d.sock"));
    if let Some(folder) = socket.parent() {
        // Process ids come round again: what an earlier run left in a folder
        // of this name was another daemon's.
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::create_dir_all(folder);
    }
    socket
}

/// Is a session already listening there?
pub fn is_live(socket: &Path) -> bool {
    socket.exists() && UnixStream::connect(socket).is_ok()
}

/// Stop the daemon at `socket`, whatever protocol it speaks. `shutdown`
/// needs no hello, so a newer `weft` stops an older daemon it could not
/// otherwise talk to, as an upgrade does before starting the new one.
pub fn stop(socket: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    send(&mut stream, &Line::Call { id: 1, call: Call::Shutdown }.encode())?;
    // Its whole answer, or the connection closing as it stops.
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let _ = BufReader::new(stream).read_line(&mut String::new());
    Ok(())
}

/// Like `stop`, it needs no hello, so an older daemon is told by a newer
/// one. Tell the daemon at `socket` that Weft `version` is installed at
/// `program`. Its refusal, when it refused.
pub fn tell_update(socket: &Path, version: &str, program: &Path) -> io::Result<Result<(), String>> {
    let mut stream = UnixStream::connect(socket)?;
    let call =
        Call::Update { version: version.into(), program: program.to_string_lossy().into_owned() };
    send(&mut stream, &Line::Call { id: 1, call }.encode())?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(match Line::decode(line.as_bytes()) {
        Some(Line::Error { message, .. }) => Err(message),
        _ => Ok(()),
    })
}

/// Drop a stale socket so a new server can bind.
pub fn clear_dead(socket: &Path) {
    if socket.exists() && UnixStream::connect(socket).is_err() {
        let _ = std::fs::remove_file(socket);
    }
}

pub fn send(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}
