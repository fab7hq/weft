//! Weft's copies of the files that went with messages: one folder each, under
//! `files/` beside `config.toml`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Delete the copies last written before `before`, but one in `needed`. Only
/// what Weft puts there goes: a plain file in a folder of its own.
pub fn clear(folder: &Path, needed: &HashSet<PathBuf>, before: SystemTime) {
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for dir in entries(folder).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        // One made just now is about to have its file.
        let mut done = dir.metadata().and_then(|m| m.modified()).is_ok_and(|at| at < before);
        for file in entries(&dir.path()) {
            let Ok(about) = file.metadata() else { continue };
            let old = about.modified().is_ok_and(|at| at < before);
            if about.is_file() && old && !needed.contains(&file.path()) {
                done |= std::fs::remove_file(file.path()).is_ok();
            }
        }
        // One that still holds something stays.
        if done {
            let _ = std::fs::remove_dir(dir.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn an_old_copy_goes_but_one_whose_message_waits_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let week = SystemTime::now() - Duration::from_secs(7 * 86_400);
        let made = |name: &str, days: u64| {
            let file = dir.path().join("files").join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let made = std::fs::File::create(&file).unwrap();
            made.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
            file
        };
        let theirs = dir.path().join("theirs.txt");
        std::fs::write(&theirs, "x").unwrap();
        let (old, new) = (made("a/shot.png", 8), made("b/shot.png", 6));
        let (waits, loose) = (made("c/a.log", 8), made("loose", 8));
        let deep = made("d/of/it.txt", 8);
        let link = dir.path().join("files/e/link");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&theirs, &link).unwrap();
        let coming = dir.path().join("files/f");
        std::fs::create_dir(&coming).unwrap();
        clear(&dir.path().join("files"), &HashSet::from([waits.clone()]), week);
        assert!(!old.exists() && !old.parent().unwrap().exists());
        assert!([new, waits, loose, deep, theirs, link, coming].iter().all(|f| f.exists()));
        clear(&dir.path().join("none"), &HashSet::new(), week);
    }
}
