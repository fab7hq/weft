//! Starts the daemon, its panes and their load; measures; writes the results.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use weft_proto::{Call, Event, Line, Lines, PROTOCOL};

use crate::probe::{self, Found, Scanner};
use crate::procs::{self, Sample};

/// This workspace.
const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// How often the daemon and its processes are sampled.
const SAMPLE_EVERY: Duration = Duration::from_millis(100);
/// What the daemon's network goes through: nothing listens there.
const NO_NETWORK: &str = "http://127.0.0.1:9";
/// A say probe is sent only this long before the window ends, so it can be
/// typed in time.
const SAY_ROOM_MS: f64 = 3000.0;
/// The client's terminal size, which each pane starts at.
const ROWS: u16 = 40;
const COLS: u16 = 120;

/// What is not measured, and why. Written with every session.
const UNSUPPORTED: &[(&str, &str)] = &[
    (
        "display",
        "Input-to-display latency ends when the echo arrives at the client in \
         `pane.output`. No client draws it here: the time a desktop or web client takes to \
         parse and paint it is not included.",
    ),
    (
        "queue wait before typing",
        "The daemon reports when a send was typed (`injected`) but not when its pane's typing \
         queue took it up, so the wait in that queue cannot be told apart from the typing \
         itself without a change to the daemon. Queue delay is reported as `pane.say` to \
         `injected`: the queue and the typing, including the wait for the screen to settle \
         after the paste.",
    ),
    (
        "stages inside the daemon",
        "The time between reading a pane's bytes and sending them to a client, and between a \
         call and its write to the pane, is not reported by the daemon; only the end-to-end \
         delays seen by the client are measured.",
    ),
    (
        "memory between samples",
        "Peak memory in the window is sampled every 100 ms; a shorter spike can be missed. \
         The kernel's lifetime peak footprint is exact but includes the daemon's start-up.",
    ),
    (
        "GPU and Neural Engine",
        "Only CPU time is measured. Sense runs on the provider its bundle's GPU check chose; \
         the run records it.",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Workload {
    Idle,
    Active,
}

impl Workload {
    fn name(self) -> &'static str {
        match self {
            Workload::Idle => "idle",
            Workload::Active => "active",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "idle" => Workload::Idle,
            "active" => Workload::Active,
            other => bail!("no workload {other:?}: idle or active"),
        })
    }
}

#[derive(Debug, Clone)]
struct Params {
    weft: PathBuf,
    out: PathBuf,
    panes: Vec<usize>,
    workloads: Vec<Workload>,
    reps: usize,
    duration_s: u64,
    settle_s: u64,
    quiet_s: u64,
    rate: u64,
    width: u64,
    key_every_ms: u64,
    say_every_ms: u64,
    loop_every_ms: u64,
    /// `None`: leave Sense out; else whether it was asked for by name.
    sense: Option<bool>,
    allow_stale: bool,
}

impl Params {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut p = Params {
            weft: Path::new(REPO).join("target/release/weft"),
            out: PathBuf::new(),
            panes: vec![1, 4, 8],
            workloads: vec![Workload::Idle, Workload::Active],
            reps: 3,
            duration_s: 60,
            settle_s: 5,
            quiet_s: 5,
            rate: 100,
            width: 100,
            key_every_ms: 250,
            say_every_ms: 10_000,
            loop_every_ms: 250,
            sense: Some(false),
            allow_stale: false,
        };
        while let Some(flag) = args.next() {
            if flag == "--allow-stale" {
                p.allow_stale = true;
                continue;
            }
            let value = args.next().with_context(|| format!("{flag} needs a value"))?;
            let number = || value.parse::<u64>().with_context(|| format!("{flag} {value}"));
            match flag.as_str() {
                "--weft" => p.weft = value.clone().into(),
                "--out" => p.out = value.clone().into(),
                "--panes" => {
                    p.panes = value
                        .split(',')
                        .map(|n| n.trim().parse::<usize>().context("--panes"))
                        .collect::<Result<_>>()?
                }
                "--workloads" => {
                    p.workloads = value
                        .split(',')
                        .map(|w| Workload::parse(w.trim()))
                        .collect::<Result<_>>()?
                }
                "--reps" => p.reps = number()? as usize,
                "--duration" => p.duration_s = number()?,
                "--settle" => p.settle_s = number()?,
                "--quiet" => p.quiet_s = number()?,
                "--rate" => p.rate = number()?,
                "--width" => p.width = number()?,
                "--key-every-ms" => p.key_every_ms = number()?,
                "--say-every-ms" => p.say_every_ms = number()?,
                "--loop-every-ms" => p.loop_every_ms = number()?,
                "--sense" => {
                    p.sense = match value.as_str() {
                        "installed" => Some(true),
                        "none" => None,
                        other => bail!("--sense {other:?}: installed or none"),
                    }
                }
                other => bail!("unknown option {other}"),
            }
        }
        if p.out.as_os_str().is_empty() {
            bail!("--out <dir> is needed: where the session's folder is made");
        }
        if p.panes.is_empty() || p.panes.contains(&0) || p.reps == 0 || p.workloads.is_empty() {
            bail!("at least one pane count, workload and repetition, none of them zero");
        }
        if !p.rate.is_multiple_of(10) || p.width < 12 || p.width >= u64::from(COLS) {
            bail!("--rate must be a multiple of 10 and --width from 12 to {}", COLS - 1);
        }
        if p.duration_s < 5 || p.key_every_ms == 0 || p.say_every_ms == 0 || p.loop_every_ms == 0 {
            bail!("--duration is at least 5 s and every cadence above zero");
        }
        Ok(p)
    }

    fn json(&self) -> Value {
        json!({
            "panes": self.panes,
            "workloads": self.workloads.iter().map(|w| w.name()).collect::<Vec<_>>(),
            "reps": self.reps,
            "duration_s": self.duration_s,
            "settle_s": self.settle_s,
            "quiet_s": self.quiet_s,
            "active_lines_per_s": self.rate,
            "active_line_width": self.width,
            "active_bytes_per_s_per_pane": self.rate * (self.width + 2),
            "key_every_ms_per_pane": self.key_every_ms,
            "say_every_ms_per_pane": self.say_every_ms,
            "loop_every_ms": self.loop_every_ms,
            "sample_every_ms": SAMPLE_EVERY.as_millis() as u64,
            "terminal": {"rows": ROWS, "cols": COLS},
            "allow_stale": self.allow_stale,
        })
    }
}

pub fn main() -> Result<()> {
    let p = Params::parse(std::env::args().skip(1))?;
    let repo = Path::new(REPO).canonicalize()?;
    let weft = p.weft.canonicalize().with_context(|| format!("{}", p.weft.display()))?;
    let fake = Path::new(crate::FAKE).canonicalize()?;
    if fake.to_string_lossy().contains(char::is_whitespace) {
        bail!("{} has a space in its path, which a pane's command cannot hold", fake.display());
    }
    let source = source_facts(&repo, &weft, p.allow_stale)?;
    let sense = SenseSource::find(p.sense)?;

    let stamp = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
    let dir = p.out.join(&stamp);
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(&fake, dir.join("fake_harness.sh"))?;
    let tool_dir = fake.parent().context("the tool's folder")?;
    let tool: serde_json::Map<String, Value> = ["main.rs", "driver.rs", "probe.rs", "procs.rs"]
        .iter()
        .map(|f| (f.to_string(), json!(sha256_file(&tool_dir.join(f)))))
        .collect();
    let session = json!({
        "tool": "pane_perf",
        "started": stamp,
        "params": p.json(),
        "machine": machine_facts(),
        "busiest_at_start": busiest(),
        "source": source,
        "fake_harness": {"path": fake, "sha256": sha256_file(&fake)},
        "tool_sha256": tool,
        "sense": sense.as_ref().map(SenseSource::json),
        "isolation": {
            "home": "a new folder per run",
            "network": format!("every proxy variable set to {NO_NETWORK}, where nothing listens"),
            "harness": "pane-perf, which no harness file names",
            "client": "weft-desktop/pane-perf",
            "shell": "/bin/sh",
        },
        "unsupported": UNSUPPORTED
            .iter()
            .map(|(k, v)| json!({"what": k, "why": v}))
            .collect::<Vec<_>>(),
    });
    write_json(&dir.join("session.json"), &session)?;
    eprintln!("pane_perf: writing {}", dir.display());

    let mut runs = Vec::new();
    for rep in 1..=p.reps {
        for &panes in &p.panes {
            for &workload in &p.workloads {
                let name = format!("{}-p{panes}-r{rep}", workload.name());
                eprintln!("pane_perf: {name}");
                let log = dir.join(format!("{name}.weftd.log"));
                let mut run = match run_one(&p, &weft, &fake, sense.as_ref(), workload, panes, &log)
                {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("pane_perf: {name} failed: {e:#}");
                        json!({"error": format!("{e:#}")})
                    }
                };
                run["name"] = json!(name);
                run["workload"] = json!(workload.name());
                run["panes"] = json!(panes);
                run["rep"] = json!(rep);
                write_json(&dir.join(format!("{name}.json")), &run)?;
                runs.push(run);
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    }
    let table = summarize(&dir, &p, &session, &runs)?;
    println!("{table}");
    println!("{}", dir.display());
    Ok(())
}

// --- one run -------------------------------------------------------------------------

fn run_one(
    p: &Params,
    weft: &Path,
    fake: &Path,
    sense: Option<&SenseSource>,
    workload: Workload,
    n: usize,
    log: &Path,
) -> Result<Value> {
    let tmp = tempfile::Builder::new().prefix("pane-perf-").tempdir()?;
    let (home, rt, project) =
        (tmp.path().join("home"), tmp.path().join("rt"), tmp.path().join("project"));
    for d in [&home, &rt, &project] {
        std::fs::create_dir_all(d)?;
    }
    std::fs::set_permissions(&rt, std::fs::Permissions::from_mode(0o700))?;
    if let Some(s) = sense {
        s.seed(&home)?;
    }
    let socket = rt.join("weft").join("weft.sock");
    if socket.as_os_str().len() > 100 {
        bail!("{} is too long for a socket", socket.display());
    }
    let load_start = loadavg();
    let busy_start = busiest();

    let mut daemon = Daemon::start(weft, &home, &rt, &project, log)?;
    let until = Instant::now() + Duration::from_secs(60);
    while !weft_proto::is_live(&socket) {
        if Instant::now() > until || daemon.exited() {
            bail!("the daemon did not listen on {} (see its log)", socket.display());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let conn = Conn::open(&socket)?;
    let hello = conn.call(
        Call::Hello { client: "weft-desktop/pane-perf".into(), protocol: PROTOCOL },
        Duration::from_secs(60),
    )?;
    let path = project.to_string_lossy().into_owned();
    conn.call(Call::Open { path, rows: ROWS, cols: COLS, raw: true }, Duration::from_secs(30))?;
    let fake = fake.display();
    let spec = match workload {
        Workload::Idle => format!("/bin/sh {fake} idle"),
        Workload::Active => {
            format!("/bin/sh {fake} active {} {} {}", p.rate, p.width, p.duration_s)
        }
    };
    let mut panes = Vec::new();
    for _ in 0..n {
        let call =
            Call::StartAgent { harness: "pane-perf".into(), spec: spec.clone(), session: None };
        let started = conn.call(call, Duration::from_secs(30))?;
        panes.push(started["pane"].as_u64().context("agent.start gave no pane")? as u32);
    }
    let shown = conn.wait(Duration::from_secs(30), |s| {
        panes.iter().all(|p| s.panes.get(p).is_some_and(|x| x.prompt))
    });
    if !shown {
        bail!("not every pane showed its prompt within 30 s");
    }
    std::thread::sleep(Duration::from_secs(p.settle_s));
    let pid = daemon.pid;

    // Quiet: every pane drawn and waiting, nothing typed.
    let (quiet_start, tq) = (Sample::take(pid), conn.now_ms());
    std::thread::sleep(Duration::from_secs(p.quiet_s));
    let (quiet_end, quiet_ms) = (Sample::take(pid), conn.now_ms() - tq);

    // The window.
    let start = Sample::take(pid);
    let driver_start = self_cpu_ns();
    let sampler = Sampler::start(pid);
    let t0 = conn.now_ms();
    conn.lock().window = Some((t0, None));
    for &pane in &panes {
        conn.send(Call::Input { pane, bytes: b"S".to_vec() })?;
    }
    let window_ms = p.duration_s as f64 * 1000.0;
    let probes = drive(&conn, p, &panes, t0, window_ms)?;
    let end = Sample::take(pid);
    let driver_end = self_cpu_ns();
    let t_end = conn.now_ms();
    if let Some(w) = conn.lock().window.as_mut() {
        w.1 = Some(t_end);
    }
    let mut peaks = sampler.stop();
    peaks.add(&start);
    peaks.add(&end);
    daemon.seen.extend(peaks.seen.iter().map(|(p, s)| (*p, *s)));

    // Late echoes and sends still being typed.
    conn.wait(Duration::from_secs(3), |s| {
        probes
            .keys
            .iter()
            .all(|(pane, k, _)| s.panes.get(pane).is_some_and(|x| x.keys.contains_key(k)))
    });
    conn.wait(Duration::from_secs(8), |s| {
        s.panes.values().all(|x| x.say_sent.len() <= x.injected.len())
    });

    let (mut metrics, detail) =
        measure(p, workload, &conn, &probes, &start, &end, &peaks, t_end - t0)?;
    let driver_ns = driver_end.saturating_sub(driver_start);
    let window_s = (t_end - t0) / 1000.0;
    metrics["driver_cpu_pct"] = json!(round(driver_ns as f64 / 1e9 / window_s * 100.0, 2));
    let quiet_pct = |ns: u64| round(ns as f64 / 1e6 / quiet_ms * 100.0, 2);
    if let (Some(a), Some(b)) = (quiet_start.daemon, quiet_end.daemon) {
        metrics["quiet_weftd_cpu_pct"] = json!(quiet_pct(b.own_ns().saturating_sub(a.own_ns())));
    }
    metrics["quiet_harness_cpu_pct"] =
        json!(quiet_pct(procs::below_cpu_ns(&quiet_start, &quiet_end)));
    let errors = conn.lock().errors.clone();

    let log_len = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
    daemon.stop(&conn);
    conn.close();
    Ok(json!({
        "window_s": round(window_s, 3),
        "metrics": metrics,
        "detail": detail,
        "daemon": {"pid": pid, "hello": {"protocol": hello["protocol"]}, "log_bytes": log_len},
        "spec": spec,
        "loadavg": {"start": load_start, "end": loadavg()},
        "busiest_at_start": busy_start,
        "errors": errors,
    }))
}

/// What the probes sent.
struct Probes {
    /// Pane, number, sent at (ms).
    keys: Vec<(u32, u64, f64)>,
    keys_held: u64,
    says_held: u64,
    loops_held: u64,
    late_max_ms: f64,
}

#[derive(Clone, Copy)]
enum Due {
    Key(usize),
    Say(usize),
    Loop,
}

/// Send every probe at its time in the window, staggered across panes.
fn drive(conn: &Conn, p: &Params, panes: &[u32], t0: f64, window_ms: f64) -> Result<Probes> {
    let n = panes.len() as f64;
    let mut plan: Vec<(f64, Due)> = Vec::new();
    for i in 0..panes.len() {
        let (key, say) = (p.key_every_ms as f64, p.say_every_ms as f64);
        let mut t = 500.0 + i as f64 * key / n;
        while t < window_ms {
            plan.push((t, Due::Key(i)));
            t += key;
        }
        let mut t = 1000.0 + i as f64 * say / n;
        while t + SAY_ROOM_MS < window_ms {
            plan.push((t, Due::Say(i)));
            t += say;
        }
    }
    let mut t = 250.0;
    while t < window_ms {
        plan.push((t, Due::Loop));
        t += p.loop_every_ms as f64;
    }
    plan.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut out =
        Probes { keys: Vec::new(), keys_held: 0, says_held: 0, loops_held: 0, late_max_ms: 0.0 };
    let mut next_key = vec![0u64; panes.len()];
    for (due, what) in plan {
        let at = t0 + due;
        let now = conn.now_ms();
        if at > now {
            std::thread::sleep(Duration::from_secs_f64((at - now) / 1000.0));
        }
        out.late_max_ms = out.late_max_ms.max(conn.now_ms() - at);
        match what {
            Due::Key(i) => {
                let pane = panes[i];
                if conn.lock().saying(pane) {
                    out.keys_held += 1;
                    continue;
                }
                let k = next_key[i];
                next_key[i] += 1;
                let sent =
                    conn.send(Call::Input { pane, bytes: probe::key(pane, k).into_bytes() })?;
                out.keys.push((pane, k, sent));
            }
            Due::Say(i) => {
                if !conn.say(panes[i])? {
                    out.says_held += 1;
                }
            }
            Due::Loop => {
                if !conn.probe_loop()? {
                    out.loops_held += 1;
                }
            }
        }
    }
    let end = t0 + window_ms;
    let now = conn.now_ms();
    if end > now {
        std::thread::sleep(Duration::from_secs_f64((end - now) / 1000.0));
    }
    Ok(out)
}

/// The run's numbers: flat `metrics`, each a number or null, and `detail`.
#[allow(clippy::too_many_arguments)]
fn measure(
    p: &Params,
    workload: Workload,
    conn: &Conn,
    probes: &Probes,
    start: &Sample,
    end: &Sample,
    peaks: &Peaks,
    window_ms: f64,
) -> Result<(Value, Value)> {
    let window_s = window_ms / 1000.0;
    let (d0, d1) = (
        start.daemon.context("the daemon was gone when the window started")?,
        end.daemon.context("the daemon was gone when the window ended")?,
    );
    let pct = |ns: u64| ns as f64 / 1e9 / window_s * 100.0;
    let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
    let below_ns = procs::below_cpu_ns(start, end);

    let s = conn.lock();
    let mut keys = Vec::new();
    let mut lost = 0u64;
    let mut per_pane: HashMap<u32, Vec<f64>> = HashMap::new();
    for (pane, k, sent) in &probes.keys {
        match s.panes.get(pane).and_then(|x| x.keys.get(k)) {
            Some(got) => {
                keys.push(got - sent);
                per_pane.entry(*pane).or_default().push(got - sent);
            }
            None => lost += 1,
        }
    }
    let (mut sends, mut echoes, mut refused, mut untyped) = (Vec::new(), Vec::new(), 0u64, 0u64);
    let mut bytes_per_s = Vec::new();
    let mut lines_per_s = Vec::new();
    let mut crossed = 0;
    for x in s.panes.values() {
        for (i, sent) in x.say_sent.iter().enumerate() {
            match x.injected.get(i) {
                Some((at, None)) => sends.push(at - sent),
                Some((_, Some(_))) => refused += 1,
                None => untyped += 1,
            }
            if let Some(at) = x.says.get(&(i as u64)) {
                echoes.push(at - sent);
            }
        }
        bytes_per_s.push(x.bytes as f64 / window_s);
        lines_per_s.push(x.newlines as f64 / window_s);
        crossed += x.crossed;
    }
    let mean = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
    let key = probe::stats(&keys);
    let send = probe::stats(&sends);
    let echo = probe::stats(&echoes);
    let looped = probe::stats(&s.loop_rtt);
    let field = |st: Option<probe::Stats>, f: fn(&probe::Stats) -> f64| st.map(|v| round(f(&v), 3));
    let mut pane_p95: Vec<(u32, f64)> =
        per_pane.iter().filter_map(|(pane, v)| Some((*pane, probe::stats(v)?.p95))).collect();
    pane_p95.sort_by_key(|(pane, _)| *pane);
    let expected_bytes = match workload {
        Workload::Idle => 0,
        Workload::Active => p.rate * (p.width + 2),
    };

    let metrics = json!({
        "weftd_cpu_pct": round(pct(d1.own_ns().saturating_sub(d0.own_ns())), 2),
        "weftd_cpu_s": round((d1.own_ns().saturating_sub(d0.own_ns())) as f64 / 1e9, 3),
        "weftd_user_s": round((d1.user_ns.saturating_sub(d0.user_ns)) as f64 / 1e9, 3),
        "weftd_sys_s": round((d1.sys_ns.saturating_sub(d0.sys_ns)) as f64 / 1e9, 3),
        "weftd_peak_rss_mb": round(mb(peaks.daemon_resident), 1),
        "weftd_peak_footprint_mb": round(mb(peaks.daemon_footprint), 1),
        "weftd_rss_at_start_mb": round(mb(d0.resident), 1),
        "weftd_lifetime_max_footprint_mb": round(mb(d1.lifetime_max_footprint), 1),
        "harness_cpu_pct": round(pct(below_ns), 2),
        "harness_cpu_s": round(below_ns as f64 / 1e9, 3),
        "harness_peak_rss_mb": round(mb(peaks.below_resident), 1),
        "harness_processes_max": peaks.below_count,
        "key_n": keys.len(),
        "key_lost": lost,
        "key_p50_ms": field(key, |v| v.p50),
        "key_p95_ms": field(key, |v| v.p95),
        "key_p99_ms": field(key, |v| v.p99),
        "key_max_ms": field(key, |v| v.max),
        "say_n": sends.len(),
        "say_refused": refused,
        "say_untyped": untyped,
        "say_send_p50_ms": field(send, |v| v.p50),
        "say_send_p95_ms": field(send, |v| v.p95),
        "say_send_max_ms": field(send, |v| v.max),
        "say_echo_p50_ms": field(echo, |v| v.p50),
        "loop_n": s.loop_rtt.len(),
        "loop_p50_ms": field(looped, |v| v.p50),
        "loop_p95_ms": field(looped, |v| v.p95),
        "loop_max_ms": field(looped, |v| v.max),
        "out_bytes_per_s_per_pane": mean(&bytes_per_s).map(|v| round(v, 1)),
        "out_lines_per_s_per_pane": mean(&lines_per_s).map(|v| round(v, 2)),
        "out_expected_bytes_per_s_per_pane": expected_bytes,
        "probes_late_max_ms": round(probes.late_max_ms, 3),
    });
    let detail = json!({
        "key": key.map(|v| v.json()),
        "key_p95_by_pane": pane_p95
            .iter()
            .map(|(p, v)| json!({"pane": p, "p95_ms": round(*v, 3)}))
            .collect::<Vec<_>>(),
        "say_send": send.map(|v| v.json()),
        "say_echo": echo.map(|v| v.json()),
        "loop": looped.map(|v| v.json()),
        "held": {"keys": probes.keys_held, "says": probes.says_held, "loops": probes.loops_held},
        "probes_in_another_panes_output": crossed,
        "samples": peaks.samples,
        "processes_seen": peaks.seen.len(),
        "process_names": peaks.names.iter().collect::<Vec<_>>(),
        "raw_ms": {
            "key": keys.iter().map(|v| round(*v, 3)).collect::<Vec<_>>(),
            "say_send": sends.iter().map(|v| round(*v, 3)).collect::<Vec<_>>(),
            "loop": s.loop_rtt.iter().map(|v| round(*v, 3)).collect::<Vec<_>>(),
        },
    });
    Ok((metrics, detail))
}

// --- the daemon ------------------------------------------------------------------------

struct Daemon {
    child: Child,
    pid: i32,
    /// Every process seen below it, by pid and start time, ended at the end
    /// if that same process is still there.
    seen: BTreeMap<i32, u64>,
}

impl Daemon {
    fn start(weft: &Path, home: &Path, rt: &Path, project: &Path, log: &Path) -> Result<Self> {
        let out = std::fs::File::create(log)?;
        let mut cmd = Command::new(weft);
        cmd.arg("--serve")
            .current_dir(project)
            .env_clear()
            .env("HOME", home)
            .env("XDG_RUNTIME_DIR", rt)
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env("LANG", std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()))
            .env("TMPDIR", std::env::temp_dir());
        for k in ["USER", "LOGNAME"] {
            if let Ok(v) = std::env::var(k) {
                cmd.env(k, v);
            }
        }
        for k in
            ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        {
            cmd.env(k, NO_NETWORK);
        }
        cmd.env("NO_PROXY", "").env("no_proxy", "");
        let child = cmd
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out)
            .process_group(0)
            .spawn()
            .with_context(|| format!("starting {}", weft.display()))?;
        let pid = child.id() as i32;
        Ok(Daemon { child, pid, seen: BTreeMap::new() })
    }

    fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Ask it to shut down; then end its process group and anything below
    /// it that is still there.
    fn stop(&mut self, conn: &Conn) {
        for (pid, u) in Sample::take(self.pid).below {
            self.seen.insert(pid, u.started);
        }
        let _ = conn.send(Call::Shutdown);
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && !self.exited() {
            std::thread::sleep(Duration::from_millis(100));
        }
        self.kill();
    }

    fn kill(&mut self) {
        if !self.exited() {
            // SAFETY: signalling a process group this driver started.
            unsafe { libc::kill(-self.pid, libc::SIGKILL) };
            let _ = self.child.wait();
        }
        for (&pid, &started) in &self.seen {
            if procs::usage(pid).is_some_and(|u| u.started == started) {
                // SAFETY: signalling a process that was below the daemon.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.kill();
    }
}

// --- the connection ----------------------------------------------------------------------

/// What the client has seen of one pane.
#[derive(Default)]
struct PaneSeen {
    scanner: Scanner,
    head: Vec<u8>,
    prompt: bool,
    /// Output in the window.
    bytes: u64,
    newlines: u64,
    /// Probe number to when its echo arrived (ms).
    keys: HashMap<u64, f64>,
    says: HashMap<u64, f64>,
    /// When each say was sent, and each `injected` with its refusal.
    say_sent: Vec<f64>,
    injected: Vec<(f64, Option<String>)>,
    /// Probes of another pane found in this one's output.
    crossed: u64,
}

#[derive(Default)]
struct Seen {
    awaited: HashSet<u64>,
    results: HashMap<u64, Result<Value, String>>,
    panes: HashMap<u32, PaneSeen>,
    loop_sent: Option<(u64, f64)>,
    loop_rtt: Vec<f64>,
    errors: Vec<String>,
    /// From when, and until when, output is counted.
    window: Option<(f64, Option<f64>)>,
    closed: bool,
}

impl Seen {
    fn saying(&self, pane: u32) -> bool {
        self.panes.get(&pane).is_some_and(|x| x.say_sent.len() > x.injected.len())
    }

    fn take(&mut self, t: f64, line: Line) {
        match line {
            Line::Result { id, result } => self.answered(id, t, Ok(result)),
            Line::Error { id, code, message } => {
                self.answered(id, t, Err(format!("{code}: {message}")))
            }
            Line::Event(Event::Output { pane, bytes, .. }) => {
                let counting = self.window.is_some_and(|(a, b)| t >= a && b.is_none_or(|b| t <= b));
                let x = self.panes.entry(pane).or_default();
                if !x.prompt {
                    x.head.extend_from_slice(&bytes);
                    x.prompt = x.head.windows(7).any(|w| w == b"ready> ");
                    let keep = x.head.len().saturating_sub(64);
                    x.head.drain(..keep);
                }
                if counting {
                    x.bytes += bytes.len() as u64;
                    x.newlines += bytes.iter().filter(|b| **b == b'\n').count() as u64;
                }
                let mut found = Vec::new();
                x.scanner.feed(&bytes, &mut |f| found.push(f));
                for f in found {
                    match f {
                        Found::Key { pane: p, n } if p == pane => {
                            x.keys.entry(n).or_insert(t);
                        }
                        Found::Say { pane: p, n } if p == pane => {
                            x.says.entry(n).or_insert(t);
                        }
                        _ => x.crossed += 1,
                    }
                }
            }
            Line::Event(Event::Injected { pane, refusal, .. }) => {
                self.panes.entry(pane).or_default().injected.push((t, refusal));
            }
            _ => {}
        }
    }

    fn answered(&mut self, id: u64, t: f64, answer: Result<Value, String>) {
        if let Some((loop_id, sent)) = self.loop_sent
            && loop_id == id
        {
            self.loop_sent = None;
            self.loop_rtt.push(t - sent);
        }
        if let Err(e) = &answer {
            self.errors.push(format!("call {id}: {e}"));
        }
        if self.awaited.remove(&id) {
            self.results.insert(id, answer);
        }
    }
}

struct Conn {
    stream: UnixStream,
    writer: Mutex<UnixStream>,
    next: AtomicU64,
    seen: Arc<(Mutex<Seen>, Condvar)>,
    origin: Instant,
    reader: Option<JoinHandle<()>>,
}

impl Conn {
    fn open(socket: &Path) -> Result<Self> {
        let stream = UnixStream::connect(socket)?;
        let seen: Arc<(Mutex<Seen>, Condvar)> = Arc::default();
        let origin = Instant::now();
        let mut lines = Lines::new(stream.try_clone()?);
        let shared = seen.clone();
        let reader = std::thread::spawn(move || {
            while let Ok(Some(line)) = lines.next() {
                let t = origin.elapsed().as_secs_f64() * 1000.0;
                let (state, changed) = &*shared;
                state.lock().expect("seen").take(t, line);
                changed.notify_all();
            }
            let (state, changed) = &*shared;
            state.lock().expect("seen").closed = true;
            changed.notify_all();
        });
        Ok(Conn {
            writer: Mutex::new(stream.try_clone()?),
            stream,
            next: AtomicU64::new(1),
            seen,
            origin,
            reader: Some(reader),
        })
    }

    fn now_ms(&self) -> f64 {
        self.origin.elapsed().as_secs_f64() * 1000.0
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.seen.0.lock().expect("seen")
    }

    /// Write `call` as `id`; when it went (ms).
    fn write(&self, id: u64, call: Call) -> Result<f64> {
        let line = Line::Call { id, call }.encode();
        let mut w = self.writer.lock().expect("writer");
        let t = self.now_ms();
        weft_proto::send(&mut *w, &line)?;
        Ok(t)
    }

    /// Send `call`, its answer not waited for; when it went.
    fn send(&self, call: Call) -> Result<f64> {
        self.write(self.next.fetch_add(1, Ordering::SeqCst), call)
    }

    /// Send `call` and wait for its answer.
    fn call(&self, call: Call, within: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        self.lock().awaited.insert(id);
        let method = format!("{call:?}").split([' ', '{']).next().unwrap_or("").to_string();
        self.write(id, call)?;
        let (state, changed) = &*self.seen;
        let until = Instant::now() + within;
        let mut s = state.lock().expect("seen");
        loop {
            if let Some(answer) = s.results.remove(&id) {
                return answer.map_err(|e| anyhow::anyhow!("{method}: {e}"));
            }
            let now = Instant::now();
            if s.closed || now >= until {
                bail!("{method}: no answer within {within:?}");
            }
            s = changed.wait_timeout(s, until - now).expect("seen").0;
        }
    }

    /// Wait until `done` holds of what has been seen, or `within` passes.
    fn wait(&self, within: Duration, done: impl Fn(&Seen) -> bool) -> bool {
        let (state, changed) = &*self.seen;
        let until = Instant::now() + within;
        let mut s = state.lock().expect("seen");
        loop {
            if done(&s) {
                return true;
            }
            let now = Instant::now();
            if s.closed || now >= until {
                return false;
            }
            s = changed.wait_timeout(s, until - now).expect("seen").0;
        }
    }

    /// Send `pane` its next say probe, unless one is still being typed.
    fn say(&self, pane: u32) -> Result<bool> {
        let n = {
            let mut s = self.lock();
            if s.saying(pane) {
                return Ok(false);
            }
            let x = s.panes.entry(pane).or_default();
            // Held as sent from before the write, so its `injected` always
            // finds it; the time is set once written.
            x.say_sent.push(f64::NAN);
            x.say_sent.len() as u64 - 1
        };
        let sent = self.send(Call::Say { pane, text: probe::say(pane, n) })?;
        if let Some(x) = self.lock().panes.get_mut(&pane) {
            x.say_sent[n as usize] = sent;
        }
        Ok(true)
    }

    /// Send the call that does no work, unless the last is unanswered.
    fn probe_loop(&self) -> Result<bool> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut s = self.lock();
        if s.loop_sent.is_some() {
            return Ok(false);
        }
        // Written under the lock, so its answer cannot be read before the
        // time it is measured from is set.
        let sent = self.write(id, Call::Available)?;
        s.loop_sent = Some((id, sent));
        Ok(true)
    }

    fn close(mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

// --- sampling --------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
struct Peaks {
    daemon_resident: u64,
    daemon_footprint: u64,
    below_resident: u64,
    below_count: usize,
    samples: usize,
    seen: BTreeMap<i32, u64>,
    names: BTreeSet<String>,
}

impl Peaks {
    fn add(&mut self, s: &Sample) {
        if let Some(d) = s.daemon {
            self.daemon_resident = self.daemon_resident.max(d.resident);
            self.daemon_footprint = self.daemon_footprint.max(d.footprint);
        }
        self.below_resident = self.below_resident.max(s.below_resident());
        self.below_count = self.below_count.max(s.below.len());
        for (pid, u) in &s.below {
            if self.seen.insert(*pid, u.started).is_none()
                && let Some(name) = procs::name(*pid)
            {
                self.names.insert(name);
            }
        }
        self.samples += 1;
    }
}

struct Sampler {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<Peaks>,
}

impl Sampler {
    fn start(pid: i32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let handle = std::thread::spawn(move || {
            let mut peaks = Peaks::default();
            while !stopped.load(Ordering::SeqCst) {
                peaks.add(&Sample::take(pid));
                std::thread::sleep(SAMPLE_EVERY);
            }
            peaks
        });
        Sampler { stop, handle }
    }

    fn stop(self) -> Peaks {
        self.stop.store(true, Ordering::SeqCst);
        self.handle.join().unwrap_or_default()
    }
}

fn self_cpu_ns() -> u64 {
    // SAFETY: an all-zero `rusage` is valid, and the call fills it.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `ru` is a valid, writable `rusage`.
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let tv = |t: libc::timeval| t.tv_sec as u64 * 1_000_000_000 + t.tv_usec as u64 * 1000;
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

fn loadavg() -> Vec<f64> {
    let mut l = [0f64; 3];
    // SAFETY: `l` holds the three values asked for.
    let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    l.iter().take(n.max(0) as usize).map(|v| round(*v, 2)).collect()
}

// --- Sense -------------------------------------------------------------------------------

/// The person's installed Sense bundle, copied into each run's home.
struct SenseSource {
    version: String,
    dir: PathBuf,
    gpu: Option<PathBuf>,
}

impl SenseSource {
    /// `None` when Sense is left out, or by default when none is installed.
    fn find(wanted: Option<bool>) -> Result<Option<Self>> {
        let Some(named) = wanted else { return Ok(None) };
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME")?);
        let root = home.join(".fab7/weft/sense");
        let found = (|| {
            let current: Value =
                serde_json::from_slice(&std::fs::read(root.join("current.json")).ok()?).ok()?;
            let version = current["version"].as_str()?.to_string();
            let mut dir = PathBuf::from(current["path"].as_str()?);
            if !dir.is_absolute() {
                dir = root.join(dir);
            }
            dir.join("manifest.json").is_file().then_some((version, dir))
        })();
        match found {
            Some((version, dir)) => {
                let gpu = Some(root.join("gpu.json")).filter(|g| g.is_file());
                Ok(Some(SenseSource { version, dir, gpu }))
            }
            None if named => bail!("--sense installed, but {} holds no bundle", root.display()),
            None => Ok(None),
        }
    }

    fn seed(&self, home: &Path) -> Result<()> {
        let root = home.join(".fab7/weft/sense");
        let to = root.join("versions").join(&self.version);
        std::fs::create_dir_all(to.parent().context("versions")?)?;
        // A clone where the file system makes them, else a copy.
        let cloned = Command::new("cp").arg("-Rc").arg(&self.dir).arg(&to).status()?.success();
        if !cloned {
            let _ = std::fs::remove_dir_all(&to);
            if !Command::new("cp").arg("-R").arg(&self.dir).arg(&to).status()?.success() {
                bail!("could not copy {}", self.dir.display());
            }
        }
        let current =
            json!({"version": self.version, "path": format!("versions/{}", self.version)});
        std::fs::write(root.join("current.json"), current.to_string())?;
        if let Some(gpu) = &self.gpu {
            std::fs::copy(gpu, root.join("gpu.json"))?;
        }
        Ok(())
    }

    fn json(&self) -> Value {
        let gpu = self.gpu.as_ref().and_then(|g| std::fs::read(g).ok());
        json!({
            "version": self.version,
            "manifest_sha256": sha256_file(&self.dir.join("manifest.json")),
            "gpu_check": gpu.and_then(|g| serde_json::from_slice::<Value>(&g).ok()),
        })
    }
}

// --- facts -------------------------------------------------------------------------------

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn sha256_file(path: &Path) -> Option<String> {
    let line = output("shasum", &["-a", "256", &path.to_string_lossy()])?;
    line.split_whitespace().next().map(str::to_string)
}

fn sha256_text(text: &str) -> Option<String> {
    use std::io::Write as _;
    let mut child = Command::new("shasum")
        .args(["-a", "256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(text.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().map(str::to_string)
}

fn machine_facts() -> Value {
    let sysctl = |k: &str| output("sysctl", &["-n", k]);
    let number = |k: &str| sysctl(k).and_then(|v| v.parse::<u64>().ok());
    // The hardware's own id, hashed: the same machine across sessions,
    // without the id itself.
    let platform = output("ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"]).and_then(|t| {
        let line = t.lines().find(|l| l.contains("IOPlatformUUID"))?.to_string();
        sha256_text(line.split('"').nth(3)?)
    });
    let power = output("pmset", &["-g", "batt"]).and_then(|t| t.lines().next().map(str::to_string));
    let low_power = output("pmset", &["-g"]).and_then(|t| {
        let line = t.lines().find(|l| l.trim_start().starts_with("lowpowermode"))?.to_string();
        line.split_whitespace().nth(1).map(|v| v == "1")
    });
    json!({
        "os": "macOS",
        "os_version": output("sw_vers", &["-productVersion"]),
        "os_build": output("sw_vers", &["-buildVersion"]),
        "arch": output("uname", &["-m"]),
        "model": sysctl("hw.model"),
        "cpu": sysctl("machdep.cpu.brand_string"),
        "logical_cpus": number("hw.logicalcpu"),
        "physical_cpus": number("hw.physicalcpu"),
        "performance_cores": number("hw.perflevel0.physicalcpu"),
        "efficiency_cores": number("hw.perflevel1.physicalcpu"),
        "memory_bytes": number("hw.memsize"),
        "machine_id_sha256": platform,
        "power": power,
        "low_power_mode": low_power,
        "loadavg": loadavg(),
    })
}

/// The five processes using the most CPU now, as `ps` reports it.
fn busiest() -> Vec<Value> {
    let Some(text) = output("ps", &["-Ao", "pcpu=,comm=", "-r"]) else { return Vec::new() };
    text.lines()
        .take(5)
        .filter_map(|l| {
            let (pct, comm) = l.trim().split_once(char::is_whitespace)?;
            let name = comm.trim().rsplit('/').next().unwrap_or(comm).to_string();
            Some(json!({"cpu_pct": pct.parse::<f64>().ok(), "program": name}))
        })
        .collect()
}

/// The commit, whether the product's sources differ from it, and whether
/// the binary is at least as new as every source it is built from.
fn source_facts(repo: &Path, weft: &Path, allow_stale: bool) -> Result<Value> {
    let r = repo.to_string_lossy();
    let git = |args: &[&str]| output("git", &[&["-C", &*r][..], args].concat());
    let commit = git(&["rev-parse", "HEAD"]).context("the workspace's commit")?;
    let product =
        ["--", "src", "crates", "Cargo.toml", "Cargo.lock", ":(exclude)crates/weftd/examples"];
    let changed: Vec<String> = git(&[&["status", "--porcelain"][..], &product[..]].concat())
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let files = git(&[&["ls-files"][..], &product[..]].concat()).unwrap_or_default();
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let newest = files.lines().filter_map(|f| modified(&repo.join(f))).max();
    let built = modified(weft).context("the binary's time")?;
    let stale = newest.is_some_and(|n| n > built);
    if stale && !allow_stale {
        bail!(
            "{} is older than its sources: run `cargo build --release --locked --bin weft`, \
             or pass --allow-stale",
            weft.display()
        );
    }
    let stamp = |t: std::time::SystemTime| jiff::Timestamp::try_from(t).ok().map(|t| t.to_string());
    Ok(json!({
        "repo": repo,
        "commit": commit,
        "product_changes": changed,
        "binary": {
            "path": weft,
            "sha256": sha256_file(weft),
            "version": output(&weft.to_string_lossy(), &["--version"]),
            "modified": stamp(built),
            "newest_source_modified": newest.and_then(stamp),
            "older_than_sources": stale,
        },
    }))
}

// --- the summary -------------------------------------------------------------------------

/// The columns of the summary table: metric, heading.
const COLUMNS: &[(&str, &str)] = &[
    ("quiet_weftd_cpu_pct", "weftd CPU % quiet"),
    ("weftd_cpu_pct", "weftd CPU %"),
    ("weftd_peak_rss_mb", "weftd peak RSS MB"),
    ("weftd_peak_footprint_mb", "weftd peak footprint MB"),
    ("harness_cpu_pct", "fake agents CPU %"),
    ("harness_peak_rss_mb", "fake agents peak RSS MB"),
    ("key_p50_ms", "key p50 ms"),
    ("key_p95_ms", "key p95 ms"),
    ("key_max_ms", "key max ms"),
    ("key_lost", "keys lost"),
    ("say_send_p50_ms", "queue (say→typed) p50 ms"),
    ("say_send_p95_ms", "queue (say→typed) p95 ms"),
    ("loop_p95_ms", "loop p95 ms"),
    ("out_bytes_per_s_per_pane", "output B/s per pane"),
];

fn summarize(dir: &Path, p: &Params, session: &Value, runs: &[Value]) -> Result<String> {
    let mut configs = Vec::new();
    let mut table = String::new();
    table.push_str("| workload | panes | runs |");
    for (_, h) in COLUMNS {
        table.push_str(&format!(" {h} |"));
    }
    table.push_str("\n|---|---|---|");
    table.push_str(&"---|".repeat(COLUMNS.len()));
    table.push('\n');
    for &w in &p.workloads {
        for &n in &p.panes {
            let mine: Vec<&Value> =
                runs.iter().filter(|r| r["workload"] == w.name() && r["panes"] == n).collect();
            let ok: Vec<&Value> = mine.iter().copied().filter(|r| r["error"].is_null()).collect();
            let keys: BTreeSet<&String> =
                ok.iter().filter_map(|r| r["metrics"].as_object()).flat_map(|m| m.keys()).collect();
            let median: serde_json::Map<String, Value> = keys
                .into_iter()
                .map(|k| {
                    let values: Vec<f64> =
                        ok.iter().filter_map(|r| r["metrics"][k.as_str()].as_f64()).collect();
                    (k.clone(), json!(probe::median(&values).map(|v| round(v, 3))))
                })
                .collect();
            table.push_str(&format!("| {} | {n} | {}/{} |", w.name(), ok.len(), mine.len()));
            for (k, _) in COLUMNS {
                match median.get(*k).and_then(Value::as_f64) {
                    Some(v) => table.push_str(&format!(" {} |", trim(v))),
                    None => table.push_str(" unsupported |"),
                }
            }
            table.push('\n');
            configs.push(json!({
                "workload": w.name(),
                "panes": n,
                "runs": mine.len(),
                "runs_ok": ok.len(),
                "failed": mine.iter().filter(|r| !r["error"].is_null())
                    .map(|r| json!({"name": r["name"], "error": r["error"]})).collect::<Vec<_>>(),
                "median": median,
            }));
        }
    }
    write_json(
        &dir.join("summary.json"),
        &json!({"session": session["started"], "statistic": "median over repetitions",
                "configs": configs}),
    )?;
    let source = &session["source"];
    let machine = &session["machine"];
    let mut md = String::new();
    md.push_str(&format!("# Pane load, {}\n\n", session["started"].as_str().unwrap_or("")));
    md.push_str(&format!(
        "{} at `{}`, binary sha256 `{}`. {} {} ({} logical CPUs), macOS {} ({}). \
         Each cell is the median of the runs. Raw samples are in each run's JSON.\n\n",
        source["binary"]["version"].as_str().unwrap_or("?"),
        source["commit"].as_str().unwrap_or("?"),
        source["binary"]["sha256"].as_str().unwrap_or("?"),
        machine["model"].as_str().unwrap_or("?"),
        machine["cpu"].as_str().unwrap_or("?"),
        machine["logical_cpus"],
        machine["os_version"].as_str().unwrap_or("?"),
        machine["os_build"].as_str().unwrap_or("?"),
    ));
    md.push_str(&table);
    md.push_str(
        "\n- **CPU %**: user and system CPU time in the window over the window's length, of one \
         core. weftd alone; the fake agents are every process below it. **quiet**: the same \
         over the seconds before the window, every pane drawn and nothing typed.\n\
         - **Peak RSS / footprint**: highest of the 100 ms samples in the window.\n\
         - **key**: `pane.input` sent to its echo in `pane.output`, as the client receives it.\n\
         - **queue (say→typed)**: `pane.say` sent to the daemon's `injected` for that pane.\n\
         - **loop**: a call that does no work (`agents.available`) to its answer.\n\n",
    );
    md.push_str("## Not measured\n\n");
    for (what, why) in UNSUPPORTED {
        md.push_str(&format!("- **{what}**: {why}\n"));
    }
    std::fs::write(dir.join("summary.md"), &md)?;
    Ok(table)
}

fn trim(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn round(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (v * f).round() / f
}

fn write_json(path: &Path, v: &Value) -> Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(v)? + "\n")
        .with_context(|| format!("{}", path.display()))
}
