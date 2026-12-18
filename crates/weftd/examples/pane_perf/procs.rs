//! A process's CPU time and memory, and its descendants, read from the
//! kernel with `proc_pid_rusage` and `proc_listchildpids` (macOS).

use std::collections::{BTreeMap, BTreeSet};

/// One process at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Its own user and system CPU time.
    pub user_ns: u64,
    pub sys_ns: u64,
    /// The CPU time of its children that ended and were waited for.
    pub child_ns: u64,
    pub resident: u64,
    /// What macOS counts as the process's memory (Activity Monitor's).
    pub footprint: u64,
    /// The highest footprint since the process started.
    pub lifetime_max_footprint: u64,
    /// When it started, in Mach ticks: with its pid, which process it is.
    pub started: u64,
}

impl Usage {
    pub fn own_ns(&self) -> u64 {
        self.user_ns + self.sys_ns
    }

    /// Its own CPU time and its waited-for children's.
    pub fn with_children_ns(&self) -> u64 {
        self.own_ns() + self.child_ns
    }
}

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
}

/// CPU times come in Mach ticks, which are not nanoseconds on Apple silicon.
fn ticks_to_ns(ticks: u64) -> u64 {
    static TIMEBASE: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    let (numer, denom) = *TIMEBASE.get_or_init(|| {
        let mut tb = Timebase { numer: 0, denom: 0 };
        // SAFETY: `tb` is a valid, writable `mach_timebase_info_data_t`.
        let ok = unsafe { mach_timebase_info(&mut tb) } == 0 && tb.denom != 0;
        if ok { (u64::from(tb.numer), u64::from(tb.denom)) } else { (1, 1) }
    });
    (u128::from(ticks) * u128::from(numer) / u128::from(denom)) as u64
}

/// `pid`'s usage now, or none once it is gone.
pub fn usage(pid: i32) -> Option<Usage> {
    // SAFETY: an all-zero `rusage_info_v4` is a valid value of a plain C struct.
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: the kernel writes one `rusage_info_v4` into `info`, as the
    // flavour asks; the pointer type is the one libproc declares.
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t,
        )
    };
    (rc == 0).then(|| Usage {
        user_ns: ticks_to_ns(info.ri_user_time),
        sys_ns: ticks_to_ns(info.ri_system_time),
        child_ns: ticks_to_ns(info.ri_child_user_time + info.ri_child_system_time),
        resident: info.ri_resident_size,
        footprint: info.ri_phys_footprint,
        lifetime_max_footprint: info.ri_lifetime_max_phys_footprint,
        started: info.ri_proc_start_abstime,
    })
}

/// `pid`'s children now.
pub fn children(pid: i32) -> Vec<i32> {
    const MAX: usize = 4096;
    let mut buf = vec![0 as libc::pid_t; MAX];
    let bytes = (MAX * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
    // SAFETY: `buf` holds `bytes` writable bytes.
    let rc = unsafe { libc::proc_listchildpids(pid, buf.as_mut_ptr().cast(), bytes) };
    if rc <= 0 {
        return Vec::new();
    }
    // Versions of libproc have answered with a count and with a byte count;
    // the buffer started zeroed, so taking up to either and dropping zeros
    // is right for both.
    buf.truncate((rc as usize).min(MAX));
    buf.into_iter().filter(|p| *p > 0).collect()
}

/// Every process below `pid`, children first.
pub fn descendants(pid: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = children(pid);
    while let Some(p) = next.pop() {
        if seen.insert(p) {
            out.push(p);
            next.extend(children(p));
        }
    }
    out
}

/// The file name of `pid`'s program.
pub fn name(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` holds as many writable bytes as the size passed.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    let path = String::from_utf8_lossy(&buf).into_owned();
    Some(path.rsplit('/').next().unwrap_or(&path).to_string())
}

/// A daemon and every process below it, at one moment.
#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub daemon: Option<Usage>,
    pub below: BTreeMap<i32, Usage>,
}

impl Sample {
    pub fn take(daemon: i32) -> Self {
        let below = descendants(daemon).into_iter().filter_map(|p| Some((p, usage(p)?))).collect();
        Sample { daemon: usage(daemon), below }
    }

    /// The resident memory of every process below, together.
    pub fn below_resident(&self) -> u64 {
        self.below.values().map(|u| u.resident).sum()
    }
}

/// The CPU time the processes below spent from `start` to `end`: a process
/// there at both, what it added; one started since, all of its own. Each
/// counts the children it waited for, so a short-lived process is counted
/// by the parent that reaped it.
pub fn below_cpu_ns(start: &Sample, end: &Sample) -> u64 {
    end.below
        .iter()
        .map(|(pid, e)| match start.below.get(pid) {
            Some(s) => e.with_children_ns().saturating_sub(s.with_children_ns()),
            None => e.with_children_ns(),
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel's count of this process's CPU time, converted, agrees with
    /// `getrusage`'s.
    #[test]
    fn cpu_time_is_in_nanoseconds() {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
        let mut x = 0u64;
        while std::time::Instant::now() < until {
            x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
        }
        // SAFETY: an all-zero `rusage` is valid, and the call fills it.
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        let got = usage(std::process::id() as i32).expect("this process");
        // SAFETY: `ru` is a valid, writable `rusage`.
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
        let tv = |t: libc::timeval| t.tv_sec as u64 * 1_000_000_000 + t.tv_usec as u64 * 1000;
        let theirs = tv(ru.ru_utime) + tv(ru.ru_stime);
        let ours = got.own_ns();
        assert!(ours >= 250_000_000, "at least the 0.3 s spun: {ours} ns");
        let gap = ours.abs_diff(theirs);
        assert!(gap < 50_000_000, "kernel {ours} ns, getrusage {theirs} ns");
        assert!(got.resident > 0 && got.footprint > 0);
    }

    #[test]
    fn a_child_is_found_below_its_parent_and_named() {
        let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        let pid = child.id() as i32;
        let me = std::process::id() as i32;
        assert!(descendants(me).contains(&pid));
        assert_eq!(name(pid).as_deref(), Some("sleep"));
        let s = Sample::take(me);
        assert!(s.below.contains_key(&pid) && s.below_resident() > 0);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn cpu_below_counts_what_each_process_added_and_all_of_a_new_one() {
        let u = |ns: u64, child: u64| Usage { user_ns: ns, child_ns: child, ..Usage::default() };
        let start =
            Sample { daemon: None, below: BTreeMap::from([(10, u(100, 0)), (11, u(50, 0))]) };
        let end =
            Sample { daemon: None, below: BTreeMap::from([(10, u(160, 40)), (12, u(30, 0))]) };
        // 10 added 60 of its own and 40 of a reaped child; 11 ended; 12 is new.
        assert_eq!(below_cpu_ns(&start, &end), 60 + 40 + 30);
    }
}
