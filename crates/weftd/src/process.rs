//! The harness process a hook ran under: the first ancestor of
//! the hook whose name is the harness's program, and when it started. Read
//! from the kernel, never by starting `ps` in a hook: on Linux from
//! `/proc/<pid>/stat` and `/proc/<pid>/cmdline`, on macOS from `proc_pidinfo`
//! and the `KERN_PROCARGS2` sysctl.

/// A process, as a hook found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    /// When it started, in the kernel's own units: a pid with another start
    /// time is another process.
    pub start: String,
}

/// What one process says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Its `comm`.
    pub name: String,
    /// The base name of its `argv[0]`, when it can be read.
    pub argv0: Option<String>,
    /// The words after `argv[0]`, when they can be read.
    pub args: Vec<String>,
    pub parent: u32,
    pub start: String,
    /// It has exited and is not yet reaped: gone, for anyone asking.
    pub zombie: bool,
}

/// Where a process stands: the cheap part of [`Info`], for looking at all of
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Life {
    pub parent: u32,
    pub start: String,
    pub zombie: bool,
}

/// The programs Weft asked something and waits for: none outlives it.
static ASKED: std::sync::Mutex<Asked> =
    std::sync::Mutex::new(Asked { groups: Vec::new(), over: false });

struct Asked {
    /// Each leads a process group of its own.
    groups: Vec<u32>,
    over: bool,
}

/// A program Weft waits for the answer of, until this is dropped.
pub struct Waited(u32);

/// `leader` runs in a process group of its own, which Weft waits for.
pub fn waits_for(leader: u32) -> Waited {
    let mut asked = ASKED.lock().expect("asked");
    asked.groups.push(leader);
    if asked.over {
        end_group(leader);
    }
    Waited(leader)
}

impl Drop for Waited {
    fn drop(&mut self) {
        ASKED.lock().expect("asked").groups.retain(|g| *g != self.0);
    }
}

/// Weft ends (`over`): so does all it waits for, and what a thread of its may
/// yet start to ask. Not `over`, it runs, and may ask.
pub fn asks_no_more(over: bool) {
    let mut asked = ASKED.lock().expect("asked");
    asked.over = over;
    if over {
        asked.groups.iter().for_each(|g| end_group(*g));
    }
}

pub fn end_group(leader: u32) {
    // SAFETY: a signal to the group of a child that Weft waits for.
    unsafe { libc::kill(-(leader as i32), libc::SIGKILL) };
}

/// Whether the process a session's receipts name still runs: that pid, with
/// that start time, and not a zombie.
pub fn alive(p: &weft_core::sessions::Process) -> bool {
    life(p.pid).is_some_and(|me| me.start == p.start && !me.zombie)
}

/// Whether a recorded process is, still, a harness's shared server: that
/// pid, with that start time, its arguments holding all of `server`.
pub fn is_server(p: &weft_core::sessions::Process, server: &[String]) -> bool {
    info(p.pid).is_some_and(|me| me.start == p.start && serves(&me.args, server))
}

/// Whether a process with these arguments is the shared server that `server`
/// tells of: a session of its own may run by some of the same words.
pub fn serves(args: &[String], server: &[String]) -> bool {
    !server.is_empty() && server.iter().all(|word| args.contains(word))
}

/// What holds the session a hook runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// Its own harness process.
    Session(Process),
    /// The harness's shared server, whose arguments hold all of the harness
    /// file's `server_args`: it holds every session, so it is no session's,
    /// and the program above it only started it.
    Server,
    /// No process running the harness's program.
    Unknown,
}

/// The first process at or above `from` whose name, or else whose
/// `argv[0]`'s base name, is `program`'s base name.
fn walk(from: u32, program: &str, server: &[String], info: &dyn Fn(u32) -> Option<Info>) -> Holder {
    let want = base(program);
    let mut pid = from;
    // A chain of processes is short; this only stops a cycle from spinning.
    for _ in 0..64 {
        let Some(me) = info(pid).filter(|_| pid != 0) else { return Holder::Unknown };
        if me.name == want || me.argv0.as_deref() == Some(want) {
            if serves(&me.args, server) {
                return Holder::Server;
            }
            return Holder::Session(Process { pid, start: me.start });
        }
        if me.parent == pid {
            return Holder::Unknown;
        }
        pid = me.parent;
    }
    Holder::Unknown
}

/// What holds the session of the hook this process runs for.
pub fn harness(program: &str, server: &[String]) -> Holder {
    walk(std::os::unix::process::parent_id(), program, server, &info)
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `/proc/<pid>/stat`: the name is between the first `(` and the last `)`,
/// since a name may hold either; after it, the state is field 3, the parent
/// field 4 and the start time, in clock ticks since boot, field 22.
#[cfg(target_os = "linux")]
fn stat(pid: u32) -> Option<(String, Life)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let name = stat.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    let parent = rest.get(1)?.parse().ok()?;
    let start = rest.get(19)?.to_string();
    Some((name, Life { parent, start, zombie: rest.first() == Some(&"Z") }))
}

#[cfg(target_os = "linux")]
pub fn info(pid: u32) -> Option<Info> {
    let (name, Life { parent, start, zombie }) = stat(pid)?;
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let mut words = cmdline.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned());
    let argv0 = words.next().filter(|a| !a.is_empty()).map(|a| base(&a).to_string());
    let mut args: Vec<String> = words.collect();
    // `cmdline` ends with a NUL, which leaves one empty word after the last.
    if args.last().is_some_and(String::is_empty) {
        args.pop();
    }
    Some(Info { name, argv0, args, parent, start, zombie })
}

/// `proc_pidinfo(PROC_PIDTBSDINFO)`: the name (`p_comm`), the parent and the
/// start time, seconds and microseconds.
#[cfg(target_os = "macos")]
fn stat(pid: u32) -> Option<(String, Life)> {
    // SAFETY: a plain C record, for which all zeroes is a value.
    let mut bsd: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `bsd` is a zeroed `proc_bsdinfo` of exactly `size` bytes.
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut bsd as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if got != size {
        return None;
    }
    let comm: Vec<u8> = bsd.pbi_comm.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    let life = Life {
        parent: bsd.pbi_ppid,
        start: format!("{}.{:06}", bsd.pbi_start_tvsec, bsd.pbi_start_tvusec),
        // `SZOMB` in <sys/proc.h>.
        zombie: bsd.pbi_status == 5,
    };
    Some((String::from_utf8_lossy(&comm).into_owned(), life))
}

/// Its argv from `KERN_PROCARGS2`.
#[cfg(target_os = "macos")]
pub fn info(pid: u32) -> Option<Info> {
    let (name, Life { parent, start, zombie }) = stat(pid)?;
    let mut words = argv(pid).unwrap_or_default().into_iter();
    let argv0 = words.next().map(|a| base(&a).to_string());
    Some(Info { name, argv0, args: words.collect(), parent, start, zombie })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn life(pid: u32) -> Option<Life> {
    stat(pid).map(|(_, life)| life)
}

/// Back once `pid`, a process weftd started, has ended. It is left to be
/// waited for by its `Child`.
pub fn until_ended(pid: u32) {
    // SAFETY: `info` is a zeroed `siginfo_t` the kernel fills in.
    while unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT)
    } == -1
        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
    {}
}

/// When a process with this start time began, in milliseconds since 1970.
#[cfg(target_os = "macos")]
pub fn began(start: &str) -> Option<i64> {
    start.parse::<f64>().ok().map(|s| (s * 1e3) as i64)
}

/// Linux counts it from the system's own start, in whole ticks of a hundredth
/// of a second. This is the end of its tick: never before it began.
#[cfg(target_os = "linux")]
pub fn began(start: &str) -> Option<i64> {
    let ticks: i64 = start.parse().ok()?;
    let mut up = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: one constant is asked for, and one time is written, to `up`.
    let (rate, got) = unsafe {
        (libc::sysconf(libc::_SC_CLK_TCK), libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut up))
    };
    if rate <= 0 || got != 0 {
        return None;
    }
    let up = i64::from(up.tv_sec) * 1000 + i64::from(up.tv_nsec) / 1_000_000;
    Some(crate::turns::now_millis() - up + (ticks + 1) * 1000 / i64::from(rate))
}

/// `KERN_PROCARGS2` holds `argc`, the executable's path, padding, then argv.
#[cfg(target_os = "macos")]
fn argv(pid: u32) -> Option<Vec<String>> {
    let buf = procargs(pid)?;
    let argc = i32::from_ne_bytes(buf[..4].try_into().ok()?) as usize;
    let rest = &buf[4..];
    let path_end = rest.iter().position(|b| *b == 0)?;
    let args = &rest[path_end..];
    let start = args.iter().position(|b| *b != 0)?;
    let words = args[start..].split(|b| *b == 0).take(argc);
    Some(words.map(|a| String::from_utf8_lossy(a).into_owned()).collect())
}

/// What a process was started with, its environment after its words, each
/// ended by a zero byte. The system leaves out the environment of its own
/// programs.
#[cfg(target_os = "macos")]
pub fn environment(pid: u32) -> Option<Vec<u8>> {
    procargs(pid)
}

#[cfg(target_os = "linux")]
pub fn environment(pid: u32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

#[cfg(target_os = "macos")]
fn procargs(pid: u32) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    // `ARG_MAX`: words and environment never take more.
    let mut buf = vec![0u8; 1024 * 1024];
    let mut len = buf.len();
    // SAFETY: `buf` is `len` bytes, and the kernel writes at most that many.
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 || len < 4 {
        return None;
    }
    buf.truncate(len);
    Some(buf)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn info(_pid: u32) -> Option<Info> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_reads_its_own_name_parent_and_start() {
        let me = info(std::process::id()).expect("this process");
        assert_eq!(me.parent, std::os::unix::process::parent_id());
        assert!(!me.name.is_empty() && !me.start.is_empty(), "{me:?}");
        assert_eq!(info(std::process::id()).unwrap().start, me.start, "the same each time");
    }

    #[test]
    fn the_harness_is_the_first_ancestor_running_its_program() {
        let me = std::process::id();
        let parent = info(me).unwrap().parent;
        let up = info(parent).expect("the parent");
        let found = walk(me, &up.name, &[], &info);
        assert_eq!(found, Holder::Session(Process { pid: parent, start: up.start.clone() }));
        // A path names its program by its base name.
        let path = format!("/somewhere/bin/{}", up.name);
        assert_eq!(walk(me, &path, &[], &info), found);
        assert_eq!(walk(me, "no-such-program-weft", &[], &info), Holder::Unknown);
    }

    #[test]
    fn a_process_reads_its_own_arguments() {
        let me = info(std::process::id()).expect("this process");
        assert_eq!(me.args, std::env::args().skip(1).collect::<Vec<_>>());
    }

    /// A chain of processes, child first: (pid, name, args).
    fn chain(links: &[(u32, &str, &[&str])]) -> impl Fn(u32) -> Option<Info> {
        let links: Vec<(u32, Info)> = links
            .iter()
            .enumerate()
            .map(|(i, (pid, name, args))| {
                let parent = links.get(i + 1).map_or(1, |l| l.0);
                let args = args.iter().map(|a| a.to_string()).collect();
                (
                    *pid,
                    Info {
                        name: name.to_string(),
                        argv0: Some(name.to_string()),
                        args,
                        parent,
                        start: format!("{pid}.1"),
                        zombie: false,
                    },
                )
            })
            .collect();
        move |pid| links.iter().find(|(p, _)| *p == pid).map(|(_, i)| i.clone())
    }

    /// A harness's shared server holds every session, so a
    /// hook under it names no session's process, not the server and not
    /// the program that started the server above it.
    #[test]
    fn a_shared_server_is_not_a_sessions_process() {
        let server = ["app-server".to_string(), "--listen".to_string()];
        let under_server = chain(&[
            (30, "sh", &["hook.sh"]),
            (20, "codex", &["app-server", "--listen", "unix://"]),
            (10, "codex", &["--yolo"]),
        ]);
        assert_eq!(walk(30, "codex", &server, &under_server), Holder::Server);
        let under_its_own = chain(&[(30, "sh", &["hook.sh"]), (10, "codex", &["--yolo"])]);
        assert_eq!(
            walk(30, "codex", &server, &under_its_own),
            Holder::Session(Process { pid: 10, start: "10.1".into() })
        );
        // A session that runs by itself, by some of the server's words.
        let alone = chain(&[(30, "sh", &["hook.sh"]), (20, "codex", &["app-server"])]);
        assert_eq!(
            walk(30, "codex", &server, &alone),
            Holder::Session(Process { pid: 20, start: "20.1".into() })
        );
        // A harness file that names no server: the first program found, as before.
        assert_eq!(
            walk(30, "codex", &[], &under_server),
            Holder::Session(Process { pid: 20, start: "20.1".into() })
        );
    }

    #[test]
    fn a_process_that_is_not_there_says_nothing() {
        assert_eq!(info(u32::MAX - 7), None);
    }

    /// It is asked a while later, by other clocks than the one it began by.
    #[test]
    fn when_a_process_began_is_told_to_the_moment() {
        let now = crate::turns::now_millis;
        let before = now();
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let after = now();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let at = began(&life(child.id()).unwrap().start).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        // To the hundredth of a second on Linux, and never too early.
        assert!((before..=after + 20).contains(&at), "{before} {at} {after}");
    }

    /// A recorded process runs while its pid has its start time; one
    /// that exited, even unreaped, or a pid reused, does not.
    #[test]
    fn a_recorded_process_is_alive_only_as_itself() {
        use weft_core::sessions::Process;
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let start = info(child.id()).unwrap().start;
        let me = Process { pid: child.id(), start: start.clone() };
        assert!(alive(&me));
        assert!(!alive(&Process { pid: child.id(), start: format!("{start}0") }), "reused");
        child.kill().unwrap();
        // Killed and not yet waited for: a zombie, which is gone.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while alive(&me) {
            assert!(std::time::Instant::now() < deadline, "a zombie still read as alive");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        child.wait().unwrap();
        assert!(!alive(&me), "reaped");
    }
}
