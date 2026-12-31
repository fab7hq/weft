//! The files Weft keeps on this machine. Each is written whole or not at all,
//! and one that cannot be read is put aside, never written over: it is the
//! person's, and may still be mended by hand.

use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

/// Write `text` to `path` whole: Weft ending in the middle leaves the file as
/// it was. The disk is not waited for, since the daemon's loop writes here.
pub(crate) fn write(path: &Path, text: impl AsRef<str>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Another program may write the same file at the same time.
    let part = beside(path, &format!("{}.part", std::process::id()));
    let written = std::fs::File::create(&part)
        .and_then(|mut f| f.write_all(text.as_ref().as_bytes()))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// As [`write()`], for what is not worth stopping for: a failure is logged.
pub(crate) fn write_or_say(path: &Path, text: impl AsRef<str>) {
    if let Err(e) = write(path, text) {
        eprintln!("weft: {} is not kept: {e}", path.display());
    }
}

/// What the JSON file at `path` holds: nothing when there is none, or when it
/// cannot be read and was put aside.
pub(crate) fn json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let read = match std::fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return None,
        Err(e) => Err(e.to_string()),
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => return None,
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
    };
    read.map_err(|why| put_aside(path, &why)).ok()
}

/// Rename a file that cannot be read, so that the next write does not end it.
fn put_aside(path: &Path, why: &str) {
    let aside = beside(path, &format!("unreadable-{}", crate::turns::now_millis()));
    let done = std::fs::rename(path, &aside).map_or_else(|e| e.to_string(), |()| "yes".into());
    eprintln!("weft: {} is unreadable ({why}); put aside: {done}", path.display());
}

fn beside(path: &Path, ending: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.{ending}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_read_is_put_aside_and_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kept.json");
        assert_eq!(json::<Vec<u8>>(&path), None, "there is none");
        write(&path, "[1,2]").unwrap();
        assert_eq!(json(&path), Some(vec![1u8, 2]));

        std::fs::write(&path, "[1,2").unwrap();
        assert_eq!(json::<Vec<u8>>(&path), None);
        write(&path, "[3]").unwrap();
        let mut held: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap())
            .collect();
        held.sort();
        assert_eq!(held, ["[1,2", "[3]"], "the old one is beside it, and nothing else");
    }
}
