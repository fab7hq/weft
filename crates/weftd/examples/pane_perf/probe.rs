//! The probes the driver types into a pane, found again in the pane's output,
//! and the statistics over their delays.

/// A probe found in a pane's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// `#<pane>:<n>;`, typed byte for byte with `pane.input`.
    Key { pane: u32, n: u64 },
    /// `%<pane>:<n>;`, sent with `pane.say`.
    Say { pane: u32, n: u64 },
}

/// The bytes of key probe `n` for `pane`.
pub fn key(pane: u32, n: u64) -> String {
    format!("#{pane}:{n};")
}

/// The text of say probe `n` for `pane`.
pub fn say(pane: u32, n: u64) -> String {
    format!("%{pane}:{n};")
}

/// The longest probe: its mark, a `u32`, `:`, a `u64` and `;`.
const LONGEST: usize = 1 + 10 + 1 + 20 + 1;

/// Finds probes in one pane's output as it arrives, chunk by chunk: a probe
/// split across chunks is found when its last byte arrives, and each probe
/// in the output is found once.
#[derive(Debug, Default)]
pub struct Scanner {
    carry: Vec<u8>,
}

impl Scanner {
    pub fn feed(&mut self, chunk: &[u8], found: &mut impl FnMut(Found)) {
        let mut buf = std::mem::take(&mut self.carry);
        buf.extend_from_slice(chunk);
        let mut i = 0;
        while i < buf.len() {
            let mark = buf[i];
            if mark != b'#' && mark != b'%' {
                i += 1;
                continue;
            }
            match parse(&buf[i + 1..]) {
                Parsed::Probe { pane, n, len } => {
                    found(if mark == b'#' {
                        Found::Key { pane, n }
                    } else {
                        Found::Say { pane, n }
                    });
                    i += 1 + len;
                }
                Parsed::Partial => {
                    if buf.len() - i <= LONGEST {
                        self.carry = buf[i..].to_vec();
                    }
                    return;
                }
                Parsed::Not => i += 1,
            }
        }
    }
}

enum Parsed {
    Probe {
        pane: u32,
        n: u64,
        len: usize,
    },
    /// The start of a probe, cut off by the end of what has arrived.
    Partial,
    Not,
}

/// `<digits>:<digits>;` at the start of `rest`.
fn parse(rest: &[u8]) -> Parsed {
    let digits = |b: &[u8]| b.iter().take_while(|c| c.is_ascii_digit()).count();
    let a = digits(rest);
    if a == rest.len() {
        return if a <= 10 { Parsed::Partial } else { Parsed::Not };
    }
    if a == 0 || a > 10 || rest[a] != b':' {
        return Parsed::Not;
    }
    let tail = &rest[a + 1..];
    let b = digits(tail);
    if b == tail.len() {
        return if b <= 20 { Parsed::Partial } else { Parsed::Not };
    }
    if b == 0 || b > 20 || tail[b] != b';' {
        return Parsed::Not;
    }
    // Digits only, so the text is ASCII; a number too large for its type is
    // no probe of ours.
    let text = |d: &[u8]| String::from_utf8_lossy(d).into_owned();
    match (text(&rest[..a]).parse::<u32>(), text(&tail[..b]).parse::<u64>()) {
        (Ok(pane), Ok(n)) => Parsed::Probe { pane, n, len: a + 1 + b + 1 },
        _ => Parsed::Not,
    }
}

/// Order statistics over delays, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub n: usize,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub mean: f64,
}

impl Stats {
    pub fn json(&self) -> serde_json::Value {
        let ms = |v: f64| (v * 1000.0).round() / 1000.0;
        serde_json::json!({"n": self.n, "p50_ms": ms(self.p50), "p95_ms": ms(self.p95),
                           "p99_ms": ms(self.p99), "max_ms": ms(self.max),
                           "mean_ms": ms(self.mean)})
    }
}

/// The statistics of `samples`; none of none.
pub fn stats(samples: &[f64]) -> Option<Stats> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    Some(Stats {
        n: sorted.len(),
        p50: rank(&sorted, 0.50),
        p95: rank(&sorted, 0.95),
        p99: rank(&sorted, 0.99),
        max: sorted[sorted.len() - 1],
        mean: sorted.iter().sum::<f64>() / sorted.len() as f64,
    })
}

/// Nearest rank: the smallest sample with at least `q` of them at or below
/// it. `sorted` is ascending and not empty.
pub fn rank(sorted: &[f64], q: f64) -> f64 {
    let k = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[k - 1]
}

/// The median: the middle value, or the mean of the two middle ones.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let m = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 { sorted[m] } else { (sorted[m - 1] + sorted[m]) / 2.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Found> {
        let mut s = Scanner::default();
        let mut found = Vec::new();
        for c in chunks {
            s.feed(c, &mut |f| found.push(f));
        }
        found
    }

    #[test]
    fn a_probe_is_found_whole_and_split_at_every_byte() {
        let whole = format!("out 000001 xxxx\r\n{}{}", key(3, 17), say(3, 2));
        let want = vec![Found::Key { pane: 3, n: 17 }, Found::Say { pane: 3, n: 2 }];
        assert_eq!(scan(&[whole.as_bytes()]), want);
        for cut in 0..=whole.len() {
            let (a, b) = whole.as_bytes().split_at(cut);
            assert_eq!(scan(&[a, b]), want, "cut at {cut}");
        }
        let bytes: Vec<&[u8]> = whole.as_bytes().chunks(1).collect();
        assert_eq!(scan(&bytes), want, "a byte at a time");
    }

    #[test]
    fn what_only_looks_like_a_probe_is_not_one() {
        assert_eq!(scan(&[b"#:1; #1:; #1;2; #a:1; %12 out 000001 x\r\n"]), vec![]);
        assert_eq!(scan(&[b"##4:5;"]), vec![Found::Key { pane: 4, n: 5 }]);
        assert_eq!(scan(&[b"#99999999999:1;"]), vec![], "a pane past u32");
        // A cut-off start that never finishes does not hold back what follows.
        assert_eq!(scan(&[b"#12", b"x #1:2;"]), vec![Found::Key { pane: 1, n: 2 }]);
    }

    #[test]
    fn probes_in_terminal_noise_are_found_in_order() {
        let noise = b"\x1b[2K\r\x1b[?25l";
        let mut out = Vec::new();
        for n in 0..50u64 {
            out.extend_from_slice(noise);
            out.extend_from_slice(key(1, n).as_bytes());
        }
        let found = scan(&out.chunks(7).collect::<Vec<_>>());
        assert_eq!(found, (0..50).map(|n| Found::Key { pane: 1, n }).collect::<Vec<_>>());
    }

    #[test]
    fn percentiles_are_nearest_rank() {
        let samples: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = stats(&samples).unwrap();
        assert_eq!((s.n, s.p50, s.p95, s.p99, s.max), (100, 50.0, 95.0, 99.0, 100.0));
        assert_eq!(s.mean, 50.5);
        let s = stats(&[7.0, 1.0, 3.0]).unwrap();
        assert_eq!((s.p50, s.p95, s.max), (3.0, 7.0, 7.0));
        assert_eq!(stats(&[]), None);
        assert_eq!(stats(&[4.0]).unwrap().p95, 4.0);
    }

    #[test]
    fn the_median_of_odd_and_even_counts() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }
}
