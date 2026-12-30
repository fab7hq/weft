//! Private links to the files an agent pointed at. A device that opens one
//! is given `/f/<token>/<name>`, which serves that one file on the tunnel's
//! port while it is in use: by range, so a large file, a PDF or a video loads
//! only what is read. A device that adds a file to a message is given
//! `/u/<token>`, which takes that one file, once. The token is the only key;
//! tokens live in memory.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::socket::ORIGIN;

/// How long a link serves its file after it was last used.
pub const LAPSE: Duration = Duration::from_secs(10 * 60);
/// How long a connection may wait between requests.
const IDLE: Duration = Duration::from_secs(30);
/// The most a request's head may hold.
const HEAD_MAX: usize = 16 * 1024;

struct Link {
    file: PathBuf,
    /// It takes the file, of this size, instead of serving it.
    takes: Option<u64>,
    device: String,
    used: Instant,
}

/// The links made, shared by the loop that makes them and the connections
/// that serve them.
#[derive(Clone, Default)]
pub struct Links(Arc<Mutex<HashMap<String, Link>>>);

impl Links {
    /// A new link to `file` for `device`: its path, `/f/<token>/<name>`.
    pub fn make(&self, file: &Path, device: &str) -> String {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("/f/{}/{}", self.add(file, None, device), escape(&name))
    }

    /// A link that takes `file` from `device`, once and only when it is of
    /// `size`: its path, `/u/<token>`.
    pub fn take(&self, file: &Path, size: u64, device: &str) -> String {
        format!("/u/{}", self.add(file, Some(size), device))
    }

    fn add(&self, file: &Path, takes: Option<u64>, device: &str) -> String {
        let token = random();
        let mut links = self.0.lock().expect("links");
        links.retain(|_, l| l.used.elapsed() < LAPSE);
        let (file, device) = (file.to_path_buf(), device.to_string());
        links.insert(token.clone(), Link { file, takes, device, used: Instant::now() });
        token
    }

    /// The file a token serves, while it has not lapsed; each use keeps it
    /// for another while, so a long video or document read goes on.
    fn file(&self, token: &str) -> Option<PathBuf> {
        let mut links = self.0.lock().expect("links");
        let live = |l: &&mut Link| l.takes.is_none() && l.used.elapsed() < LAPSE;
        let link = links.get_mut(token).filter(live)?;
        link.used = Instant::now();
        Some(link.file.clone())
    }

    /// The file a token takes, and its size, while it has not lapsed.
    fn place(&self, token: &str) -> Option<(PathBuf, u64)> {
        let mut links = self.0.lock().expect("links");
        let link = links.get_mut(token).filter(|l| l.used.elapsed() < LAPSE)?;
        link.used = Instant::now();
        Some((link.file.clone(), link.takes?))
    }

    /// A device that is no longer allowed: its links stop serving.
    pub fn forget(&self, device: &str) {
        self.0.lock().expect("links").retain(|_, l| l.device != device);
    }
}

/// 32 random bytes, as they may stand in a URL's path or a file's name.
pub fn random() -> String {
    use base64ct::{Base64UrlUnpadded, Encoding};
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).expect("the system's randomness");
    Base64UrlUnpadded::encode_string(&raw)
}

/// Whether a connection's first bytes ask for a link rather than the
/// WebSocket.
pub fn asks_for_link(first: &[u8]) -> bool {
    [&b"GET /f/"[..], b"HEAD /f/", b"OPTIONS /f/", b"PUT /u/", b"OPTIONS /u/"]
        .iter()
        .any(|m| first.starts_with(m))
}

/// Answer a connection's requests for links until it closes, idles, or asks
/// for something else.
pub fn serve(stream: TcpStream, links: &Links) {
    if stream.set_read_timeout(Some(IDLE)).is_err() {
        return;
    }
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    while let Some(mut request) = head(&mut reader) {
        let answer = match request.method.as_str() {
            "PUT" => take(&mut request, &mut reader, links),
            _ => answer(&request, links),
        };
        if write(&mut out, &request, answer).is_err() || !request.keep_alive {
            return;
        }
    }
}

struct Request {
    method: String,
    target: String,
    range: Option<String>,
    /// How long its body is; none when it does not say.
    length: Option<u64>,
    /// Its body comes in pieces, each with its own length.
    chunked: bool,
    keep_alive: bool,
}

/// One request's head; `None` at the end of the connection or on one that
/// is not a link's.
fn head(reader: &mut impl BufRead) -> Option<Request> {
    let mut line = String::new();
    let mut read = 0;
    let mut next = |line: &mut String| -> Option<()> {
        line.clear();
        let n = reader.by_ref().take((HEAD_MAX - read) as u64).read_line(line).ok()?;
        read += n;
        (n > 0 && line.ends_with('\n')).then_some(())
    };
    next(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    let mut request = Request {
        method: method.to_string(),
        target: target.to_string(),
        range: None,
        length: None,
        chunked: false,
        keep_alive: version == "HTTP/1.1",
    };
    if !asks_for_link(format!("{method} {target}").as_bytes()) {
        return None;
    }
    loop {
        next(&mut line)?;
        let l = line.trim_end();
        if l.is_empty() {
            return Some(request);
        }
        let Some((name, value)) = l.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "range" => request.range = Some(value.to_string()),
            "content-length" => request.length = Some(value.parse().ok()?),
            "transfer-encoding" => request.chunked = value.eq_ignore_ascii_case("chunked"),
            "connection" if value.eq_ignore_ascii_case("close") => request.keep_alive = false,
            "connection" if value.eq_ignore_ascii_case("keep-alive") => request.keep_alive = true,
            _ => {}
        }
    }
}

/// Take a file into its place: whole and of the size it was said to have, or
/// not at all. Sent again after it was taken, it is heard and not kept.
fn take(request: &mut Request, reader: &mut impl BufRead, links: &Links) -> Answer {
    let token = request.target.strip_prefix("/u/").unwrap_or_default();
    let taken = match links.place(token) {
        None => Err(404),
        Some((_, size)) if request.length.is_some_and(|l| l != size) => Err(400),
        Some((file, size)) => {
            let body: Box<dyn Read> = match (request.chunked, request.length) {
                (true, _) => Box::new(Chunks { from: reader, left: 0, over: false }),
                (false, Some(_)) => Box::new(reader.take(size)),
                (false, None) => Box::new(std::io::empty()),
            };
            keep(body, &file, size)
        }
    };
    // What is left of its body is no request.
    request.keep_alive &= taken.is_ok();
    let headers = vec![
        ("Access-Control-Allow-Origin", ORIGIN.to_string()),
        ("Vary", "Origin".to_string()),
        ("Content-Length", "0".to_string()),
    ];
    Answer { status: taken.map_or_else(|status| status, |()| 204), headers, body: None }
}

fn keep(mut body: impl Read, file: &Path, size: u64) -> Result<(), u16> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let whole = |n: std::io::Result<u64>| n.ok().filter(|n| *n == size).ok_or(400u16).map(|_| ());
    if file.exists() {
        return whole(std::io::copy(&mut body, &mut std::io::sink()));
    }
    let dir = file.parent().ok_or(500u16)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|_| 500u16)?;
    let part = dir.join(format!(".{}", random()));
    let kept = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part);
    // One byte more than it may have tells one that is too long.
    let kept = kept.map_err(|_| 500u16).and_then(|mut out| {
        whole(std::io::copy(&mut body.take(size + 1), &mut out))?;
        std::fs::rename(&part, file).map_err(|_| 500)
    });
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// A body sent in pieces.
struct Chunks<'a, R> {
    from: &'a mut R,
    left: u64,
    over: bool,
}

impl<R: BufRead> Read for Chunks<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let cut = || std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
        let line = |from: &mut R| {
            let mut line = String::new();
            from.by_ref().take(1024).read_line(&mut line)?;
            if line.ends_with('\n') { Ok(line) } else { Err(cut()) }
        };
        if self.over || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let size = line(self.from)?;
            let size = size.split(';').next().unwrap_or_default().trim();
            self.left = u64::from_str_radix(size, 16).map_err(|_| cut())?;
            if self.left == 0 {
                while !line(self.from)?.trim().is_empty() {}
                self.over = true;
                return Ok(0);
            }
        }
        let n = self.from.by_ref().take(self.left).read(buf)?;
        if n == 0 {
            return Err(cut());
        }
        self.left -= n as u64;
        if self.left == 0 {
            line(self.from)?;
        }
        Ok(n)
    }
}

/// What a request is answered: a status, its headers, and the span of the
/// file sent.
#[derive(Debug, PartialEq)]
struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Option<(PathBuf, u64, u64)>,
}

fn answer(request: &Request, links: &Links) -> Answer {
    let cors =
        vec![("Access-Control-Allow-Origin", ORIGIN.to_string()), ("Vary", "Origin".to_string())];
    let bare = |status, mut headers: Vec<(&'static str, String)>| {
        headers.push(("Content-Length", "0".into()));
        Answer { status, headers, body: None }
    };
    if request.method == "OPTIONS" {
        let mut h = cors;
        let (methods, headers) = match request.target.starts_with("/u/") {
            true => ("PUT, OPTIONS", "Content-Type"),
            false => ("GET, HEAD, OPTIONS", "Range"),
        };
        h.push(("Access-Control-Allow-Methods", methods.into()));
        h.push(("Access-Control-Allow-Headers", headers.into()));
        h.push(("Access-Control-Max-Age", "600".into()));
        return bare(204, h);
    }
    let path = request.target.split('?').next().unwrap_or_default();
    let token = path.strip_prefix("/f/").and_then(|r| r.split('/').next()).unwrap_or("");
    let found = links.file(token).and_then(|f| std::fs::metadata(&f).ok().map(|m| (f, m)));
    let Some((file, meta)) = found.filter(|(_, m)| m.is_file()) else { return bare(404, cors) };
    let size = meta.len();
    let name = file.to_string_lossy();
    let mut h = cors;
    h.push((
        "Access-Control-Expose-Headers",
        "Content-Length, Content-Range, Accept-Ranges, Last-Modified".into(),
    ));
    h.push(("Content-Type", weft_core::files::mime_of(&name).to_string()));
    h.push(("Accept-Ranges", "bytes".into()));
    h.push(("Cache-Control", "no-store".into()));
    h.push(("X-Content-Type-Options", "nosniff".into()));
    if let Ok(t) = meta.modified() {
        h.push(("Last-Modified", http_date(t)));
    }
    if weft_core::files::kind_of(&name) == Some(weft_core::files::FileKind::Html) {
        // Opened anywhere, the page runs in an origin of its own.
        h.push(("Content-Security-Policy", "sandbox allow-scripts".into()));
    }
    let (status, from, len) = match request.range.as_deref().map(|r| span(r, size)) {
        None => (200, 0, size),
        Some(Some((from, to))) => {
            h.push(("Content-Range", format!("bytes {from}-{to}/{size}")));
            (206, from, to - from + 1)
        }
        Some(None) => {
            h.push(("Content-Range", format!("bytes */{size}")));
            return bare(416, h);
        }
    };
    h.push(("Content-Length", len.to_string()));
    let body = (request.method == "GET").then_some((file, from, len));
    Answer { status, headers: h, body }
}

/// The bytes `Range` asks for, first and last, inclusive: one range only.
/// `None` when it cannot be met.
fn span(range: &str, size: u64) -> Option<(u64, u64)> {
    let spec = range.strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let (from, to) = match (a.is_empty(), b.is_empty()) {
        (true, false) => {
            let n = b.parse::<u64>().ok()?.min(size);
            (size.checked_sub(n)?, size.checked_sub(1)?)
        }
        (false, _) => {
            let from = a.parse::<u64>().ok()?;
            let to = if b.is_empty() { size.saturating_sub(1) } else { b.parse::<u64>().ok()? };
            (from, to.min(size.saturating_sub(1)))
        }
        (true, true) => return None,
    };
    (from <= to && from < size).then_some((from, to))
}

fn write(out: &mut TcpStream, request: &Request, a: Answer) -> std::io::Result<()> {
    let reason = match a.status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Range Not Satisfiable",
    };
    let mut head = format!("HTTP/1.1 {} {reason}\r\n", a.status);
    for (k, v) in &a.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(if request.keep_alive {
        "Connection: keep-alive\r\n\r\n"
    } else {
        "Connection: close\r\n\r\n"
    });
    out.write_all(head.as_bytes())?;
    if let Some((file, from, len)) = a.body {
        let mut f = std::fs::File::open(file)?;
        f.seek(SeekFrom::Start(from))?;
        let sent = std::io::copy(&mut f.take(len), out)?;
        if sent < len {
            // The file shrank while it was sent: the length promised is a lie.
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
    }
    out.flush()
}

/// A name as it may stand in a URL's path.
fn escape(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A time as HTTP writes it: `Sun, 22 Nov 2026 09:20:00 GMT`.
fn http_date(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days % 7) as usize];
    let months =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{weekday}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
        months[(month - 1) as usize],
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(target: &str, range: Option<&str>) -> Request {
        Request {
            method: "GET".into(),
            target: target.into(),
            range: range.map(str::to_string),
            length: None,
            chunked: false,
            keep_alive: true,
        }
    }

    fn header<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
        a.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }

    #[test]
    fn a_range_is_one_span_inside_the_file() {
        assert_eq!(span("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(span("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(span("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(span("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(span("bytes=1000-", 1000), None);
        assert_eq!(span("bytes=5-1", 1000), None);
        assert_eq!(span("bytes=0-1,5-6", 1000), None);
        assert_eq!(span("items=0-1", 1000), None);
        assert_eq!(span("bytes=0-0", 0), None);
    }

    #[test]
    fn a_link_serves_its_file_whole_or_by_range_and_nothing_else() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("q3 report.html");
        std::fs::write(&file, vec![b'x'; 1000]).unwrap();
        let links = Links::default();
        let link = links.make(&file, "d_1");
        assert!(link.starts_with("/f/") && link.ends_with("/q3%20report.html"), "{link}");

        let whole = answer(&get(&link, None), &links);
        assert_eq!((whole.status, header(&whole, "Content-Length")), (200, Some("1000")));
        assert_eq!(header(&whole, "Content-Type"), Some("text/html; charset=utf-8"));
        assert_eq!(header(&whole, "Content-Security-Policy"), Some("sandbox allow-scripts"));
        assert_eq!(header(&whole, "Cache-Control"), Some("no-store"));
        assert_eq!(header(&whole, "Access-Control-Allow-Origin"), Some(ORIGIN));
        assert!(header(&whole, "Last-Modified").is_some_and(|d| d.ends_with(" GMT")));

        let part = answer(&get(&link, Some("bytes=10-19")), &links);
        assert_eq!(part.status, 206);
        assert_eq!(header(&part, "Content-Range"), Some("bytes 10-19/1000"));
        assert_eq!(part.body, Some((file.clone(), 10, 10)));

        let past = answer(&get(&link, Some("bytes=5000-")), &links);
        assert_eq!((past.status, header(&past, "Content-Range")), (416, Some("bytes */1000")));

        assert_eq!(answer(&get("/f/forged/q3.html", None), &links).status, 404);
        links.forget("d_1");
        assert_eq!(answer(&get(&link, None), &links).status, 404, "its device was forgotten");
    }

    /// A whole file is taken into its place, in one piece or in many; one cut
    /// off, or of another size, leaves nothing there and may come again.
    #[test]
    fn a_link_takes_its_one_file_only_whole_and_once() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("files/x/a photo.jpg");
        let links = Links::default();
        let link = links.take(&file, 10, "d_1");
        let put = |link: &str, head: &str, body: &str| {
            let said = format!("PUT {link} HTTP/1.1\r\n{head}\r\n\r\n{body}");
            let mut reader = std::io::Cursor::new(said.into_bytes());
            let mut request = head_of(&mut reader);
            let status = take(&mut request, &mut reader, &links).status;
            (status, request.keep_alive)
        };
        let there = || std::fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(put(&link, "Content-Length: 10", "01234"), (400, false), "cut off");
        assert_eq!(put(&link, "Content-Length: 11", "0123456789a"), (400, false));
        assert_eq!(
            put(&link, "Transfer-Encoding: chunked", "b\r\n0123456789a\r\n0\r\n\r\n").0,
            400
        );
        assert_eq!(put(&link, "Transfer-Encoding: chunked", "4\r\n0123\r\n6\r\n45").0, 400);
        assert_eq!(there(), 0);
        let pieces = "4\r\n0123\r\n6;x=y\r\n456789\r\n0\r\n\r\n";
        assert_eq!(put(&link, "Transfer-Encoding: chunked", pieces), (204, true));
        assert_eq!((std::fs::read(&file).unwrap(), there()), (b"0123456789".to_vec(), 1));
        // Its answer was lost and it comes again: the first one stays.
        assert_eq!(put(&link, "Content-Length: 10", "9876543210"), (204, true));
        assert_eq!(std::fs::read(&file).unwrap(), b"0123456789");
        // Neither kind of link does the other's.
        let token = link.strip_prefix("/u/").unwrap();
        assert_eq!(answer(&get(&format!("/f/{token}/a"), None), &links).status, 404);
        let served = links.make(&file, "d_1");
        let token = served.split('/').nth(2).unwrap();
        assert_eq!(put(&format!("/u/{token}"), "Content-Length: 1", "x").0, 404);
        links.forget("d_1");
        assert_eq!(put(&link, "Content-Length: 10", "0123456789").0, 404);
    }

    fn head_of(reader: &mut impl BufRead) -> Request {
        head(reader).expect("a head")
    }

    #[test]
    fn a_gone_file_is_not_found_and_a_preflight_allows_range() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("a.csv");
        std::fs::write(&file, "a,b\n").unwrap();
        let links = Links::default();
        let link = links.make(&file, "d_1");
        let pre = Request { method: "OPTIONS".into(), ..get(&link, None) };
        let a = answer(&pre, &links);
        assert_eq!((a.status, header(&a, "Access-Control-Allow-Headers")), (204, Some("Range")));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(answer(&get(&link, None), &links).status, 404);
    }

    #[test]
    fn only_link_requests_are_taken_from_the_websocket() {
        assert!(asks_for_link(b"GET /f/abc/x.pdf HTTP/1.1\r\n"));
        assert!(asks_for_link(b"OPTIONS /f/abc/x.pdf HTTP/1.1\r\n"));
        assert!(asks_for_link(b"PUT /u/abc H") && asks_for_link(b"OPTIONS /u/a"));
        assert!(!asks_for_link(b"PUT /f/abc H"));
        assert!(!asks_for_link(b"GET /ws HTTP/1.1\r\n"));
        assert!(!asks_for_link(b"GET /fx HTTP/1.1\r\n"));
    }

    #[test]
    fn dates_are_written_as_http_writes_them() {
        let t = UNIX_EPOCH + Duration::from_secs(1_795_339_200);
        assert_eq!(http_date(t), "Sun, 22 Nov 2026 09:20:00 GMT");
        assert_eq!(http_date(UNIX_EPOCH), "Thu, 01 Jan 1970 00:00:00 GMT");
    }
}
