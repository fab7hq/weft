//! One message on the socket: written, and read back.

use super::*;

/// One line on the wire: a call, its answer, or an event.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Call { id: u64, call: Call },
    Result { id: u64, result: Value },
    Error { id: u64, code: String, message: String },
    Event(Event),
}

pub(super) const ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Pane output is arbitrary bytes and JSON holds text, so what crosses is
/// base64. A third larger, and paid only by a client that asked for output.
pub(super) fn b64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

pub(super) fn un_b64(text: &str) -> Option<Vec<u8>> {
    let (mut acc, mut bits) = (0u32, 0u8);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for ch in text.bytes() {
        let six = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => continue,
            _ => return None,
        };
        acc = acc << 6 | six as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

impl Line {
    /// One line, newline included.
    pub fn encode(&self) -> Vec<u8> {
        let v = match self {
            Line::Call { id, call } => {
                let (method, params) = call.parts();
                let mut line = json!({"id": id, "method": method, "params": params});
                if let Call::Once { act, .. } = call {
                    line["act"] = json!(act);
                }
                line
            }
            Line::Result { id, result } => json!({"id": id, "result": result}),
            Line::Error { id, code, message } => {
                json!({"id": id, "error": {"code": code, "message": message}})
            }
            Line::Event(e) => {
                let (method, params) = e.parts();
                json!({"method": method, "params": params})
            }
        };
        let mut out = serde_json::to_vec(&v).unwrap_or_default();
        out.push(b'\n');
        out
    }

    pub fn decode(line: &[u8]) -> Option<Self> {
        let v: Value = serde_json::from_slice(line).ok()?;
        let id = v.get("id").and_then(Value::as_u64);
        if let Some(err) = v.get("error") {
            return Some(Line::Error {
                id: id?,
                code: err.get("code")?.as_str()?.to_string(),
                message: err.get("message")?.as_str()?.to_string(),
            });
        }
        if let Some(result) = v.get("result") {
            return Some(Line::Result { id: id?, result: result.clone() });
        }
        let method = v.get("method")?.as_str()?;
        let params = v.get("params").cloned().unwrap_or_else(|| json!({}));
        match id {
            Some(id) => {
                let call = Call::of(method, &params)?;
                let call = match v.get("act").and_then(Value::as_str) {
                    Some(act) => Call::Once { act: act.to_string(), call: Box::new(call) },
                    None => call,
                };
                Some(Line::Call { id, call })
            }
            None => Some(Line::Event(Event::of(method, &params)?)),
        }
    }
}

/// Lines off a socket, one JSON object each.
pub struct Lines<R> {
    pub(super) inner: BufReader<R>,
}

impl<R: Read> Lines<R> {
    pub fn new(inner: R) -> Self {
        Self { inner: BufReader::new(inner) }
    }

    /// The next message, or `None` at the end. A line that does not parse is
    /// skipped: one client's bad message is not the session's problem.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> io::Result<Option<Line>> {
        loop {
            let mut buf = Vec::new();
            let n = self.inner.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut buf)?;
            if n == 0 {
                return Ok(None);
            }
            if let Some(line) = Line::decode(&buf) {
                return Ok(Some(line));
            }
        }
    }
}
