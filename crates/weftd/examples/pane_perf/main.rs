//! Pane load: the daemon's CPU time, memory and delays while it runs 1, 4 or
//! 8 panes of a fake agent, idle or streaming, measured the same way on every
//! run and repeated.
//!
//!   cargo build --release --locked --bin weft
//!   cargo run --release -p weftd --example pane_perf -- --out <dir> [options]
//!
//! Each run starts the release `weft --serve` with a socket, a home and a
//! project of its own, and nothing of the person's but a copy of their
//! installed Sense bundle (`--sense none` leaves it out). Its network is an
//! unreachable proxy, so its release checks fail at once and nothing is
//! fetched. A client named as the desktop opens the project with raw output
//! and starts each pane as `/bin/sh fake_harness.sh <workload>`, in a harness
//! no file names. Once every pane shows its prompt and `--settle` seconds
//! have passed, `--quiet` seconds are measured with nothing typed. Then the
//! measured window of `--duration` seconds starts: each pane gets the byte
//! that starts its workload, and then, staggered across panes,
//!
//! - a key probe (`#<pane>:<n>;`, `pane.input`) every `--key-every-ms`,
//!   timed until its echo arrives in that pane's `pane.output`;
//! - a say probe (`%<pane>:<n>;`, `pane.say`) every `--say-every-ms`, timed
//!   until the daemon's `injected` for that pane; no key probe goes to a pane
//!   while its say is being typed, so the probes do not hold its screen
//!   moving;
//! - a call that does no work (`agents.available`) every `--loop-every-ms`,
//!   timed until its answer.
//!
//! The daemon and every process below it are sampled every 100 ms.
//!
//! Options: `--weft <path>` (default: this workspace's
//! `target/release/weft`), `--panes 1,4,8`, `--workloads idle,active`,
//! `--reps 3`, `--duration 60`, `--settle 5`, `--quiet 5`, `--rate 100`
//! (lines a second, active), `--width 100`, `--key-every-ms 250`,
//! `--say-every-ms 10000`, `--loop-every-ms 250`, `--sense installed|none`
//! (installed by default when there is one), `--allow-stale` (run a binary
//! older than its sources).
//!
//! It writes `<out>/<UTC time>/`: `session.json` (the machine, the binary,
//! the source, the parameters and what is not measured), one
//! `<workload>-p<panes>-r<rep>.json` per run with its samples and the
//! daemon's log beside it, and `summary.json` and `summary.md` with each
//! configuration's median over its repetitions. macOS only.

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod probe;

#[cfg(target_os = "macos")]
mod driver;
#[cfg(target_os = "macos")]
mod procs;

/// The fake agent every pane runs.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/pane_perf/fake_harness.sh");

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    driver::main()
}

#[cfg(not(target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("pane_perf reads the kernel's process accounting, which it does on macOS only")
}

/// The fake agent, run as a pane runs it but on pipes.
#[cfg(test)]
mod fake {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn run(args: &[&str], input: &[u8]) -> (Vec<u8>, Duration) {
        let started = Instant::now();
        let mut child = Command::new("/bin/sh")
            .arg(super::FAKE)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        assert!(child.wait().unwrap().success());
        (out, started.elapsed())
    }

    #[test]
    fn idle_draws_its_prompt_takes_the_start_byte_and_echoes_the_rest() {
        let (out, _) = run(&["idle"], b"S#1:0;%1:0;\r");
        assert_eq!(out, b"fake idle ready> #1:0;%1:0;\r");
    }

    #[test]
    fn active_prints_exactly_its_lines_at_its_rate() {
        let (rate, width, seconds) = (50u64, 40usize, 2u64);
        let (rate_s, width_s, seconds_s) = (rate.to_string(), width.to_string(), "2");
        let (out, took) = run(&["active", &rate_s, &width_s, seconds_s], b"S#1:7;");
        let text = String::from_utf8(out).unwrap();
        let body = text.strip_prefix("fake active ready> ").expect("its prompt first");
        // The echo comes as soon as the printer starts, the lines after.
        let echo = body.find("#1:7;").expect("the echo");
        let lines: String = format!("{}{}", &body[..echo], &body[echo + 5..]);
        let lines: Vec<&str> = lines.split_terminator("\r\n").collect();
        assert_eq!(lines.len() as u64, rate * seconds, "every line, once");
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(line.len(), width, "line {i} is {width} wide: {line:?}");
            assert_eq!(&line[..11], format!("out {:06} ", i + 1), "in order");
            assert!(!line.contains(['#', '%', ':', ';']), "nothing a probe is made of");
        }
        let want = Duration::from_secs(seconds);
        assert!(took >= want, "not faster than its rate: {took:?}");
        assert!(took < want + Duration::from_millis(1500), "and not far slower: {took:?}");
    }
}
