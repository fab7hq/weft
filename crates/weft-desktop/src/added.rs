//! The files the person added to a message, until it is sent. A file goes by
//! its own path. A picture larger than any app gives its model, one in a form
//! not every app takes, and one that was copied are kept as a file of Weft's.

use std::io::{Error, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

/// The longest side a picture goes with.
const SIDE: u32 = 2000;
/// What is shown of a picture beside its name, twice as fine as it is large.
const SHOWN: (u32, u32) = (88, 60);

/// A picture as it is shown beside its name: a PNG.
pub type Shown = Arc<Vec<u8>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    pub id: u64,
    pub name: String,
    pub shown: Option<Shown>,
    /// Where it is; none until it is ready to go.
    pub file: Option<PathBuf>,
}

/// What the person gave: a file of theirs, or a picture that was copied.
#[derive(Debug, Clone)]
pub enum Given {
    File(PathBuf),
    Copied { bytes: Vec<u8>, ending: &'static str },
}

impl Given {
    pub fn name(&self) -> String {
        match self {
            Given::File(path) => name_of(path),
            Given::Copied { .. } => weft_core::words::word("composer.screenshot").into(),
        }
    }
}

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Where Weft keeps the files that go with messages.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".fab7/weft/files"))
}

/// What was given, ready to go, and what is shown of it. A picture that does
/// not read here goes as it is.
pub fn ready(given: Given, folder: &Path) -> std::io::Result<(PathBuf, Option<Shown>)> {
    let path = match given {
        Given::File(path) if path.is_file() => path,
        Given::File(_) => return Err(ErrorKind::NotFound.into()),
        Given::Copied { bytes, ending } => keep(folder, &format!("screenshot.{ending}"), &bytes)?,
    };
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let read = match ending.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" => read(&path),
        _ => None,
    };
    let Some(picture) = read else { return Ok((path, None)) };
    let as_it_is = weft_core::files::picture_type(&path.to_string_lossy()).is_some();
    let large = picture.width().max(picture.height()) > SIDE;
    let shown = Some(small(&picture)?);
    // One that moves is no longer itself as a still.
    if ending == "gif" || (as_it_is && !large) {
        return Ok((path, shown));
    }
    let picture = match large {
        true => picture.resize(SIDE, SIDE, FilterType::Triangle),
        false => picture,
    };
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let kept =
        keep(folder, &format!("{stem}.jpg"), &written(&on_white(&picture), ImageFormat::Jpeg)?)?;
    Ok((kept, shown))
}

/// What is shown of a picture that was sent; none when it does not read.
pub fn shown(path: &Path) -> Option<Shown> {
    small(&read(path)?).ok()
}

fn small(picture: &DynamicImage) -> std::io::Result<Shown> {
    let small = picture.resize_to_fill(SHOWN.0, SHOWN.1, FilterType::Triangle);
    Ok(Arc::new(written(&small, ImageFormat::Png)?))
}

/// A picture the way up it was taken.
fn read(path: &Path) -> Option<DynamicImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let way = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(way);
    Some(picture)
}

/// A JPEG has nothing to see through.
fn on_white(picture: &DynamicImage) -> DynamicImage {
    let mut on = picture.to_rgba8();
    for p in on.pixels_mut() {
        let [r, g, b, a] = p.0.map(u32::from);
        let mix = |c: u32| ((c * a + 255 * (255 - a)) / 255) as u8;
        p.0 = [mix(r), mix(g), mix(b), 255];
    }
    DynamicImage::ImageRgba8(on).into_rgb8().into()
}

fn written(picture: &DynamicImage, as_a: ImageFormat) -> std::io::Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, as_a).map_err(Error::other)?;
    Ok(out.into_inner())
}

/// A folder of its own under Weft's, which only the person reads.
fn own(folder: &Path) -> std::io::Result<PathBuf> {
    let private = |all| {
        let mut dir = std::fs::DirBuilder::new();
        dir.recursive(all).mode(0o700);
        dir
    };
    private(true).create(folder)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let mut n = now.unwrap_or_default().as_nanos();
    loop {
        let dir = folder.join(n.to_string());
        match private(false).create(&dir) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            made => return made.map(|()| dir),
        }
    }
}

fn keep(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let path = own(folder)?.join(name);
    let mut file =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    file.write_all(bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(dir: &Path, name: &str, (w, h): (u32, u32)) -> PathBuf {
        let path = dir.join(name);
        DynamicImage::new_rgba8(w, h).save(&path).unwrap();
        path
    }

    #[test]
    fn a_large_picture_is_made_smaller_and_any_other_file_is_as_it_was() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("weft/files");
        let ready = |path: &Path| ready(Given::File(path.into()), &folder).unwrap();

        let small = picture(t.path(), "small.png", (1200, 800));
        let (path, shown) = ready(&small);
        assert_eq!(path, small);
        assert_eq!(read_size(&shown.unwrap()), SHOWN);
        let log = t.path().join("login.log");
        std::fs::write(&log, "401").unwrap();
        assert_eq!(ready(&log), (log, None));
        let broken = t.path().join("broken.png");
        std::fs::write(&broken, "no picture").unwrap();
        assert_eq!(ready(&broken), (broken, None), "as it is");
        assert!(!folder.exists(), "nothing of these is kept twice");

        let (path, _) = ready(&picture(t.path(), "photo.png", (3000, 4000)));
        assert!(path.starts_with(&folder) && path.ends_with("photo.jpg"), "{path:?}");
        assert_eq!(read_size(&std::fs::read(&path).unwrap()), (1500, 2000));
        // What was seen through is white, not black.
        assert_eq!(image::open(&path).unwrap().to_rgb8().get_pixel(0, 0).0, [255, 255, 255]);
        let (path, _) = ready(&picture(t.path(), "scan.tiff", (30, 40)));
        assert!(path.ends_with("scan.jpg"), "a form not every app takes: {path:?}");
    }

    fn read_size(bytes: &[u8]) -> (u32, u32) {
        let picture = image::load_from_memory(bytes).unwrap();
        (picture.width(), picture.height())
    }

    #[test]
    fn a_copied_picture_is_kept_where_only_the_person_reads_it() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let bytes = std::fs::read(picture(t.path(), "a.png", (9, 9))).unwrap();
        let folder = t.path().join("files");
        let given = || Given::Copied { bytes: bytes.clone(), ending: "png" };
        let (one, _) = ready(given(), &folder).unwrap();
        let (two, _) = ready(given(), &folder).unwrap();
        assert_ne!(one, two);
        assert_eq!(std::fs::read(&one).unwrap(), bytes);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&one), mode(one.parent().unwrap()), mode(&folder)), (0o600, 0o700, 0o700));
        let folder_given = ready(Given::File(t.path().into()), &folder);
        assert_eq!(folder_given.unwrap_err().kind(), ErrorKind::NotFound);
    }
}
