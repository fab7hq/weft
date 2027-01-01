//! The languages the person added, in a folder of Weft's: each downloaded
//! from one fixed version, taken only when it is what was meant to come, and
//! unpacked.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest as _, Sha256};
use weft_core::voice::{File, Pack};

use crate::outside::Outside;

/// Where the files come from, and which there are.
#[derive(Clone)]
pub struct Source {
    pub from: String,
    pub packs: Vec<Pack>,
    pub speech: File,
    pub language: File,
    /// The pack that comes by itself, once.
    pub first: Option<&'static str>,
}

impl Default for Source {
    fn default() -> Self {
        use weft_core::voice::{FIRST, FROM, LANGUAGE, PACKS, SPEECH};
        Source {
            from: FROM.into(),
            packs: PACKS.to_vec(),
            speech: SPEECH,
            language: LANGUAGE,
            first: Some(FIRST),
        }
    }
}

pub fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.tzf"))
}

/// Says that the first pack came or was taken out, so it comes by itself no
/// more.
const GIVEN: &str = "given";

pub fn is_given(dir: &Path) -> bool {
    dir.join(GIVEN).is_file()
}

pub fn give(dir: &Path) {
    if let Err(e) = std::fs::write(dir.join(GIVEN), "") {
        eprintln!("weft: {GIVEN} was not kept in {}: {e}", dir.display());
    }
}

/// Download a pack, and what every pack needs. Whether it came: not when
/// `stop` was set meanwhile. `told` hears how much of it did.
pub fn add(
    out: &dyn Outside,
    source: &Source,
    dir: &Path,
    pack: &Pack,
    (told, stop): (&dyn Fn(u64), &AtomicBool),
) -> Result<(), String> {
    let name = format!("{}.tzf", pack.id);
    let own = File { name: "", size: pack.size, sha256: pack.sha256 };
    for shared in [&source.speech, &source.language] {
        if !dir.join(shared.name).is_file() {
            get(out, &source.from, dir, (shared.name, shared), (&|_| {}, stop))?;
        }
    }
    get(out, &source.from, dir, (&name, &own), (told, stop))
}

fn get(
    out: &dyn Outside,
    from: &str,
    dir: &Path,
    (name, meant): (&str, &File),
    (told, stop): (&dyn Fn(u64), &AtomicBool),
) -> Result<(), String> {
    // Two packs at once may want the same shared file: each its own copy.
    let part = tempfile(dir, name);
    let came = out.fetch(&format!("{from}/{name}.gz"), &part, told, stop).and_then(|()| {
        let packed = std::fs::read(&part).map_err(|e| e.to_string())?;
        let sha: String = Sha256::digest(&packed).iter().map(|b| format!("{b:02x}")).collect();
        if sha != meant.sha256 {
            return Err(format!("{name} is not the file that was meant to come"));
        }
        let mut whole = Vec::new();
        flate2::read::GzDecoder::new(&packed[..])
            .read_to_end(&mut whole)
            .map_err(|e| e.to_string())?;
        std::fs::write(&part, whole).map_err(|e| e.to_string())?;
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        std::fs::rename(&part, dir.join(name)).map_err(|e| e.to_string())
    });
    if came.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    came
}

fn tempfile(dir: &Path, name: &str) -> PathBuf {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{name}.{}-{n}.part", std::process::id()))
}

/// What a download the daemon did not see the end of left.
pub fn clear_parts(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(".part") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
