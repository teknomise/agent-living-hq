//! Resource Manager (E04.05): what this environment really offers, how much of it executions may
//! have, and whether one more may start.
//!
//! The Executor measures and holds the policy, because it is the one that is on the host. The
//! Control Plane decides, with the reservations of the registry, and the Executor looks again when
//! the instruction arrives. Both use `decide`. A reservation is not a list of its own: it stands on
//! the execution attempt and is held for as long as the attempt is open.
//!
//! A number that could not be read is `None`. It is never taken for zero and never for "no limit".

use crate::containment::Containment;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const MIB: u64 = 1024 * 1024;

/// What one execution, or all of them, may have. A share, not consumption.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amounts {
    /// Thousandths of a CPU.
    pub cpu_milli: u64,
    pub memory_bytes: u64,
    /// Processes and threads, as the kernel counts them.
    pub pids: u64,
}

/// One resource of the environment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    /// What the machine has.
    pub host: Option<u64>,
    /// The tightest limit set on this environment; `None` = none is set.
    pub limit: Option<u64>,
    /// What can be used here. `None` = unknown.
    pub effective: Option<u64>,
    pub used: Option<u64>,
    pub available: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    pub name: String,
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}

/// Share of the last ten seconds in which something had to wait, in hundredths of a percent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pressure {
    pub cpu: Option<u64>,
    pub memory: Option<u64>,
    pub io: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Capacity {
    pub cpu_milli: Level,
    pub memory_bytes: Level,
    pub pids: Level,
    pub disks: Vec<Disk>,
    pub pressure: Pressure,
    /// "2", "1" or "none".
    pub cgroup_version: String,
    /// Controllers this environment sees.
    pub controllers: Vec<String>,
    /// What could not be read, and why.
    pub unknown: Vec<String>,
    /// CPU time used by everything in this environment so far; for the rate between two looks.
    pub cpu_total_us: Option<u64>,
}

/// Where to read. The real roots, or a directory of a test.
pub struct Roots<'a> {
    pub proc: &'a Path,
    /// Put before every path of a mount point.
    pub prefix: &'a Path,
}

impl Roots<'static> {
    pub fn real() -> Self {
        Self {
            proc: Path::new("/proc"),
            prefix: Path::new("/"),
        }
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A cgroup limit. No file = that controller does not limit here; "max" = no limit. Anything that
/// cannot be understood is an error, not "no limit".
fn limit_in(dir: &Path, file: &str) -> Result<Option<u64>, String> {
    let path = dir.join(file);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let bad = || format!("{}: not understood: {:?}", path.display(), text.trim());
    let mut words = text.split_whitespace();
    let first = words.next().ok_or_else(bad)?;
    if first == "max" {
        return Ok(None);
    }
    let n: u64 = first.parse().map_err(|_| bad())?;
    match words.next() {
        None => Ok(Some(n)),
        // cpu.max: quota and period.
        Some(period) => match period.parse::<u64>() {
            Ok(p) if p > 0 => Ok(Some(n.saturating_mul(1000) / p)),
            _ => Err(bad()),
        },
    }
}

/// `key value` lines (`cpu.stat`, `memory.stat`, `memory.events`, ...).
pub(crate) fn keyed(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(' ')?;
        (k == key).then(|| v.trim().parse().ok())?
    })
}

/// `some avg10=1.23 ...` in hundredths of a percent.
pub(crate) fn pressure_of(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("some "))?;
    let value = line
        .split_whitespace()
        .find_map(|w| w.strip_prefix("avg10="))?;
    let (whole, part) = value.split_once('.')?;
    Some(whole.parse::<u64>().ok()? * 100 + part.get(..2)?.parse::<u64>().ok()?)
}

/// The cgroups that limit this process, its own first. An error = they cannot be seen, so nothing is
/// known about limits.
fn cgroup_levels(roots: &Roots<'_>) -> Result<Vec<PathBuf>, String> {
    let own = read(&roots.proc.join("self/cgroup"))?;
    let v1 = own.lines().any(|l| {
        let name = l.split(':').nth(1).unwrap_or("");
        !name.is_empty() && !name.starts_with("name=")
    });
    if v1 {
        return Err("cgroup v1 limits are not read".into());
    }
    let path = own
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .ok_or("no cgroup v2 membership")?;
    let mounts = read(&roots.proc.join("self/mountinfo"))?;
    let (root, point) = mounts
        .lines()
        .find_map(|l| {
            let (left, right) = l.split_once(" - ")?;
            (right.split(' ').next()? == "cgroup2").then_some(())?;
            let mut words = left.split(' ').skip(3);
            Some((words.next()?.to_string(), words.next()?.to_string()))
        })
        .ok_or("cgroup v2 is not mounted")?;
    let below = Path::new(path)
        .strip_prefix(&root)
        .ok()
        .filter(|p| !p.components().any(|c| c.as_os_str() == ".."))
        .ok_or("the own cgroup is outside of what is mounted")?;
    let top = roots.prefix.join(point.trim_start_matches('/'));
    let mut dir = top.join(below);
    if !dir.is_dir() {
        return Err(format!("{} is not there", dir.display()));
    }
    let mut out = vec![dir.clone()];
    while dir != top && dir.pop() {
        out.push(dir.clone());
    }
    Ok(out)
}

/// Directory of the cgroup this process is in.
pub fn own_cgroup() -> Result<PathBuf, String> {
    Ok(cgroup_levels(&Roots::real())?.swap_remove(0))
}

fn tightest(limits: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    limits.flatten().min()
}

impl Capacity {
    /// Look now. `disks`: names and paths of the places that must not run full.
    pub fn probe(roots: &Roots<'_>, disks: &[(&str, &Path)]) -> Self {
        let mut c = Self::default();
        let levels = cgroup_levels(roots);
        c.cgroup_version = match &levels {
            Ok(_) => "2",
            Err(e) if e.contains("v1") => "1",
            Err(_) => "none",
        }
        .into();
        if let Err(e) = &levels {
            c.unknown.push(format!("limits: {e}"));
        }
        let dirs: &[PathBuf] = levels.as_deref().unwrap_or(&[]);
        if let Some(own) = dirs.first() {
            c.controllers = read(&own.join("cgroup.controllers"))
                .unwrap_or_default()
                .split_whitespace()
                .map(String::from)
                .collect();
        }
        // One limit that cannot be read makes the whole answer unknown.
        let limits = |file: &str, unknown: &mut Vec<String>| -> Option<Vec<Option<u64>>> {
            if dirs.is_empty() {
                return None;
            }
            let all: Result<Vec<_>, _> = dirs.iter().map(|d| limit_in(d, file)).collect();
            all.map_err(|e| unknown.push(e)).ok()
        };

        // CPU
        let host = read(&roots.proc.join("cpuinfo"))
            .ok()
            .map(|t| t.lines().filter(|l| l.starts_with("processor")).count() as u64 * 1000)
            .filter(|n| *n > 0);
        let set = limits("cpu.max", &mut c.unknown);
        let mine = (roots.proc == Path::new("/proc")).then(affinity).flatten();
        let limit = tightest(
            set.iter()
                .flatten()
                .copied()
                .chain([mine.filter(|m| Some(*m) != host)]),
        );
        c.cpu_milli = Level {
            host,
            limit,
            effective: set
                .as_ref()
                .and(host)
                .map(|h| limit.map_or(h, |l| l.min(h))),
            used: None,
            available: None,
        };
        c.cpu_total_us = dirs
            .last()
            .and_then(|d| keyed(&read(&d.join("cpu.stat")).ok()?, "usage_usec"));

        // Memory. The page cache a cgroup could give back is not counted as used.
        let info = read(&roots.proc.join("meminfo")).unwrap_or_default();
        let kib = |key: &str| {
            let line = info.lines().find_map(|l| l.strip_prefix(key))?;
            let n: u64 = line
                .trim_start_matches(':')
                .split_whitespace()
                .next()?
                .parse()
                .ok()?;
            Some(n * 1024)
        };
        let (host, free) = (kib("MemTotal"), kib("MemAvailable"));
        let set = limits("memory.max", &mut c.unknown);
        let used_in = |dir: &Path| {
            let now: u64 = read(&dir.join("memory.current"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            let cache = keyed(&read(&dir.join("memory.stat")).ok()?, "inactive_file")?;
            Some(now.saturating_sub(cache))
        };
        c.memory_bytes = level(
            host,
            host.zip(free).map(|(h, f)| h.saturating_sub(f)),
            set,
            dirs,
            used_in,
        );

        // Processes and threads.
        let number = |name: &str| {
            read(&roots.proc.join(name))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
        };
        let host = number("sys/kernel/pid_max")
            .zip(number("sys/kernel/threads-max"))
            .map(|(a, b)| a.min(b));
        let running = read(&roots.proc.join("loadavg")).ok().and_then(|t| {
            let total = t.split_whitespace().nth(3)?.split('/').nth(1)?.to_string();
            total.parse::<u64>().ok()
        });
        let set = limits("pids.max", &mut c.unknown);
        let used_in = |dir: &Path| read(&dir.join("pids.current")).ok()?.trim().parse().ok();
        c.pids = level(host, running, set, dirs, used_in);

        c.disks = disks.iter().map(|(name, path)| disk(name, path)).collect();
        let pressure = |what: &str| {
            dirs.last()
                .and_then(|d| read(&d.join(format!("{what}.pressure"))).ok())
                .or_else(|| read(&roots.proc.join("pressure").join(what)).ok())
                .and_then(|t| pressure_of(&t))
        };
        c.pressure = Pressure {
            cpu: pressure("cpu"),
            memory: pressure("memory"),
            io: pressure("io"),
        };
        c
    }
}

/// A resource with a stock. What is left is the least of what is left at every level that limits.
fn level(
    host: Option<u64>,
    host_used: Option<u64>,
    limits: Option<Vec<Option<u64>>>,
    dirs: &[PathBuf],
    used_in: impl Fn(&Path) -> Option<u64>,
) -> Level {
    let limit = tightest(limits.iter().flatten().copied());
    let effective = limits
        .as_ref()
        .and(host)
        .map(|h| limit.map_or(h, |l| l.min(h)));
    let mut left = host.zip(host_used).map(|(h, u)| h.saturating_sub(u));
    if limits.is_none() {
        left = None;
    }
    for (dir, max) in dirs.iter().zip(limits.iter().flatten()) {
        if let Some(max) = max {
            left = left
                .zip(used_in(dir))
                .map(|(left, used)| left.min(max.saturating_sub(used)));
        }
    }
    Level {
        host,
        limit,
        effective,
        used: effective.zip(left).map(|(e, l)| e.saturating_sub(l)),
        available: left,
    }
}

/// CPUs this process may run on.
fn affinity() -> Option<u64> {
    // SAFETY: a plain bit set, filled in by the call.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        let size = std::mem::size_of::<libc::cpu_set_t>();
        (libc::sched_getaffinity(0, size, &mut set) == 0)
            .then(|| libc::CPU_COUNT(&set) as u64 * 1000)
    }
}

fn disk(name: &str, path: &Path) -> Disk {
    use std::os::unix::ffi::OsStrExt;
    let stat = std::ffi::CString::new(path.as_os_str().as_bytes())
        .ok()
        .and_then(|p| {
            // SAFETY: `p` ends with a zero byte and `s` is filled in by the call.
            unsafe {
                let mut s: libc::statvfs = std::mem::zeroed();
                (libc::statvfs(p.as_ptr(), &mut s) == 0).then_some(s)
            }
        });
    Disk {
        name: name.to_string(),
        total_bytes: stat.map(|s| s.f_blocks * s.f_frsize),
        available_bytes: stat.map(|s| s.f_bavail * s.f_frsize),
    }
}

/// What somebody configured. Empty = derived from the measured capacity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub reserve: [Option<u64>; 3],
    pub budget: [Option<u64>; 3],
    pub attempt: [Option<u64>; 3],
    pub min_free_disk_bytes: Option<u64>,
    pub max_memory_pressure: Option<u64>,
    pub enforcement_required: bool,
}

impl Settings {
    /// A value that is there and cannot be used stops the start: guessing a limit is worse.
    pub fn from(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let number = |name: &str, unit: u64| match var(name).filter(|v| !v.trim().is_empty()) {
            None => Ok(None),
            Some(v) => match v.trim().parse::<u64>() {
                Ok(n) if n > 0 => Ok(Some(n.saturating_mul(unit))),
                _ => Err(format!("{name} must be a whole number above 0, not {v:?}")),
            },
        };
        let three = |what: &str| -> Result<[Option<u64>; 3], String> {
            Ok([
                number(&format!("AHQ_{what}_CPU_MILLI"), 1)?,
                number(&format!("AHQ_{what}_MEMORY_MB"), MIB)?,
                number(&format!("AHQ_{what}_PIDS"), 1)?,
            ])
        };
        let required = match var("AHQ_RESOURCE_ENFORCEMENT").as_deref() {
            None | Some("" | "auto") => false,
            Some("required") => true,
            Some(v) => {
                return Err(format!(
                    "AHQ_RESOURCE_ENFORCEMENT must be auto or required, not {v:?}"
                ))
            }
        };
        Ok(Self {
            reserve: three("RESERVE")?,
            budget: three("BUDGET")?,
            attempt: three("ATTEMPT")?,
            min_free_disk_bytes: number("AHQ_MIN_FREE_DISK_MB", MIB)?,
            max_memory_pressure: number("AHQ_MAX_MEMORY_PRESSURE_PCT", 100)?,
            enforcement_required: required,
        })
    }
}

/// The policy in force. `None` in a budget or a share: it could not be derived, so nothing starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    /// Changes when any number in it does.
    pub revision: String,
    /// `None` = no limit (tests with harmless runtimes only).
    pub slots: Option<u64>,
    /// Kept free for the Executor, the Control Plane, the database and everything else here.
    pub reserve: [Option<u64>; 3],
    pub budget: [Option<u64>; 3],
    pub attempt: [Option<u64>; 3],
    /// Per disk, in the order of `Capacity::disks`.
    pub min_free_disk_bytes: Vec<Option<u64>>,
    /// Hundredths of a percent.
    pub max_memory_pressure: u64,
    pub enforcement_required: bool,
}

const NAMES: [&str; 3] = ["cpu", "memory", "pids"];
const SHORT: [&str; 3] = [
    "CPU_CAPACITY_INSUFFICIENT",
    "MEMORY_CAPACITY_INSUFFICIENT",
    "PID_CAPACITY_INSUFFICIENT",
];

fn levels(c: &Capacity) -> [&Level; 3] {
    [&c.cpu_milli, &c.memory_bytes, &c.pids]
}

fn listed(a: &Amounts) -> [u64; 3] {
    [a.cpu_milli, a.memory_bytes, a.pids]
}

impl Policy {
    /// Without settings: a quarter of what can be used here is kept free, one execution gets at
    /// most a quarter of the rest, and 5 % of a disk (at most 10 GiB) stays free. A budget that
    /// somebody set never reaches into the reserve.
    pub fn resolve(s: &Settings, c: &Capacity, slots: Option<u64>) -> Self {
        let effective = levels(c).map(|l| l.effective);
        let pick = |f: &dyn Fn(usize) -> Option<u64>| [f(0), f(1), f(2)];
        let reserve = pick(&|i| s.reserve[i].or(effective[i].map(|e| e.div_ceil(4))));
        let budget = pick(&|i| {
            let most = effective[i]
                .zip(reserve[i])
                .map(|(e, r)| e.saturating_sub(r));
            match (s.budget[i], most) {
                (Some(set), Some(most)) => Some(set.min(most)),
                (set, most) => set.or(most),
            }
        });
        let attempt = pick(&|i| s.attempt[i].or(budget[i].map(|b| (b / 4).max(1))));
        let mut p = Self {
            revision: String::new(),
            slots,
            reserve,
            budget,
            attempt,
            min_free_disk_bytes: c
                .disks
                .iter()
                .map(|d| {
                    s.min_free_disk_bytes
                        .or(d.total_bytes.map(|t| (t / 20).min(10 * 1024 * MIB)))
                })
                .collect(),
            max_memory_pressure: s.max_memory_pressure.unwrap_or(5000),
            enforcement_required: s.enforcement_required,
        };
        let text = serde_json::to_string(&p).unwrap_or_default();
        let digest = format!("{:x}", Sha256::digest(text.as_bytes()));
        p.revision = format!("rp-{}", &digest[..12]);
        p
    }

    /// What one execution gets; `None` = not known for all of them.
    pub fn share(&self) -> Option<Amounts> {
        let [cpu_milli, memory_bytes, pids] = self.attempt;
        Some(Amounts {
            cpu_milli: cpu_milli?,
            memory_bytes: memory_bytes?,
            pids: pids?,
        })
    }
}

/// What the Executor tells about resources.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub measured_ms: u64,
    pub capacity: Capacity,
    /// CPU in use here between the last two looks.
    pub cpu_used_milli: Option<u64>,
    pub policy: Policy,
    pub containment: String,
    /// Limits are applied by the kernel, and that was tried out.
    pub enforceable: bool,
    /// Why not; empty when they are.
    pub enforcement_missing: Vec<String>,
}

/// What open executions hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub slots: u64,
    /// Of those: ended or lost without proof.
    pub unresolved: u64,
    pub amounts: Amounts,
    /// What of that is in use already, as far as it was measured.
    pub used: Amounts,
}

/// One reason not to start. The code is part of the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reason {
    pub code: &'static str,
    pub resource: &'static str,
    pub needed: Option<u64>,
    pub available: Option<u64>,
}

impl Reason {
    /// Another execution is in the way, not the size of the host.
    pub fn is_about_slots(&self) -> bool {
        matches!(self.code, SLOT_EXHAUSTED | UNRESOLVED_EXECUTION)
    }
}

pub const SLOT_EXHAUSTED: &str = "EXECUTION_SLOT_EXHAUSTED";
pub const UNRESOLVED_EXECUTION: &str = "UNRESOLVED_EXECUTION";

/// The part that needs no measurement: slots and budget against what is held. It also holds while
/// nobody can ask the host.
pub fn within_policy(p: &Policy, held: &Held) -> Vec<Reason> {
    let mut out = Vec::new();
    let mut add = |code, resource, needed: Option<u64>, available: Option<u64>| {
        out.push(Reason {
            code,
            resource,
            needed,
            available,
        });
    };
    if let Some(slots) = p.slots.filter(|s| held.slots >= *s) {
        let code = if held.unresolved > 0 {
            UNRESOLVED_EXECUTION
        } else {
            SLOT_EXHAUSTED
        };
        add(
            code,
            "slot",
            Some(1),
            Some(slots.saturating_sub(held.slots)),
        );
    }
    for (i, held_by) in listed(&held.amounts).into_iter().enumerate() {
        let (Some(need), Some(budget)) = (p.attempt[i], p.budget[i]) else {
            add("CAPACITY_UNKNOWN", NAMES[i], p.attempt[i], None);
            continue;
        };
        let left = budget.saturating_sub(held_by);
        if need > left {
            add(SHORT[i], NAMES[i], Some(need), Some(left));
        }
    }
    out
}

/// Whether one more execution may start, and if not, every reason. No reason = it may.
pub fn decide(r: &Report, held: &Held) -> Vec<Reason> {
    let p = &r.policy;
    let mut out = within_policy(p, held);
    let short: Vec<&str> = out.iter().map(|r| r.resource).collect();
    let mut add = |code, resource, needed: Option<u64>, available: Option<u64>| {
        out.push(Reason {
            code,
            resource,
            needed,
            available,
        });
    };
    if r.containment == Containment::Unverified.as_str() {
        add("CONTAINMENT_UNVERIFIED", "containment", None, None);
    }
    if p.enforcement_required && !r.enforceable {
        add("LIMITS_NOT_ENFORCEABLE", "containment", None, None);
    }
    let (held_by, used) = (listed(&held.amounts), listed(&held.used));
    for (i, level) in levels(&r.capacity).into_iter().enumerate() {
        let Some(need) = p.attempt[i].filter(|_| !short.contains(&NAMES[i])) else {
            continue;
        };
        // CPU time is shared out anew all the time: there is no stock that could be used up.
        if NAMES[i] == "cpu" {
            continue;
        }
        // What others use here counts as well. Promised and not yet used is not free either.
        let promised = held_by[i].saturating_sub(used[i]);
        let free = level.available.map(|a| {
            a.saturating_sub(promised)
                .saturating_sub(p.reserve[i].unwrap_or(0))
        });
        match free {
            None => add("CAPACITY_UNKNOWN", NAMES[i], Some(need), None),
            Some(free) if need > free => add(SHORT[i], NAMES[i], Some(need), Some(free)),
            Some(_) => {}
        }
    }
    for (disk, min) in r.capacity.disks.iter().zip(&p.min_free_disk_bytes) {
        match (disk.available_bytes, min) {
            (Some(free), Some(min)) if free >= *min => {}
            (Some(free), Some(min)) => add("DISK_PRESSURE", "disk", Some(*min), Some(free)),
            _ => add("CAPACITY_UNKNOWN", "disk", None, None),
        }
    }
    if let Some(now) = r.capacity.pressure.memory {
        if now > p.max_memory_pressure {
            add("MEMORY_PRESSURE", "memory", None, None);
        }
    }
    out
}

/// The numbers of `Amounts` in an answer.
pub fn amounts_json(a: Option<Amounts>) -> Value {
    a.map_or(Value::Null, |a| json!(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up `/proc` and cgroup tree.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ahq-res-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let f = Self(dir);
            f.put("proc/cpuinfo", &"processor\t: 0\nmodel\n".repeat(8));
            f.put(
                "proc/meminfo",
                "MemTotal: 16777216 kB\nMemAvailable: 8388608 kB\n",
            );
            f.put("proc/sys/kernel/pid_max", "4194304\n");
            f.put("proc/sys/kernel/threads-max", "100000\n");
            f.put("proc/loadavg", "0.1 0.2 0.3 2/1000 99\n");
            f.put("proc/self/cgroup", "0::/box/run\n");
            f.put(
                "proc/self/mountinfo",
                "1 2 0:3 / /proc rw - proc proc rw\n4 5 0:6 / /cg ro,nosuid - cgroup2 cgroup rw\n",
            );
            f.put("cg/box/run/cgroup.controllers", "cpu memory pids\n");
            f
        }
        fn put(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn look(&self) -> Capacity {
            let roots = Roots {
                proc: &self.0.join("proc"),
                prefix: &self.0,
            };
            Capacity::probe(&roots, &[("workspaces", &self.0)])
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const GIB: u64 = 1024 * MIB;

    /// T01: the host, unless something above this process is tighter; at any height.
    #[test]
    fn effective_capacity_is_the_tightest_limit_not_the_host() {
        let f = Fake::new("t01");
        let c = f.look();
        assert_eq!(c.cpu_milli.effective, Some(8000));
        assert_eq!(c.memory_bytes.effective, Some(16 * GIB));
        assert_eq!(c.memory_bytes.available, Some(8 * GIB));
        assert_eq!(
            (c.pids.effective, c.pids.available),
            (Some(100_000), Some(99_000))
        );
        assert_eq!(c.controllers, ["cpu", "memory", "pids"]);

        f.put("cg/box/run/cpu.max", "max 100000\n");
        f.put("cg/box/cpu.max", "250000 100000\n");
        f.put("cg/box/memory.max", &format!("{}\n", 4 * GIB));
        f.put("cg/box/memory.current", &format!("{}\n", 3 * GIB));
        f.put(
            "cg/box/memory.stat",
            &format!("anon 5\ninactive_file {GIB}\n"),
        );
        f.put("cg/box/run/pids.max", "200\n");
        f.put("cg/box/run/pids.current", "50\n");
        let c = f.look();
        assert_eq!(
            (c.cpu_milli.host, c.cpu_milli.effective),
            (Some(8000), Some(2500))
        );
        assert_eq!(c.memory_bytes.host, Some(16 * GIB));
        assert_eq!(c.memory_bytes.effective, Some(4 * GIB));
        assert_eq!(c.memory_bytes.used, Some(2 * GIB));
        assert_eq!(c.memory_bytes.available, Some(2 * GIB));
        assert_eq!((c.pids.effective, c.pids.available), (Some(200), Some(150)));
        assert!(c.unknown.is_empty(), "{:?}", c.unknown);
    }

    /// T02, T18: what cannot be read is unknown; that starts nothing and is said.
    #[test]
    fn what_is_unknown_is_neither_nothing_nor_unlimited() {
        let f = Fake::new("t02");
        f.put("cg/box/memory.max", "a lot\n");
        let c = f.look();
        assert_eq!(c.memory_bytes.effective, None);
        assert_eq!(c.memory_bytes.available, None);
        assert_eq!(c.memory_bytes.host, Some(16 * GIB));
        assert!(c.unknown[0].contains("memory.max"), "{:?}", c.unknown);
        assert_eq!(c.cpu_milli.effective, Some(8000));
        let codes = |c: Capacity, s: &Settings| -> Vec<(&str, &str)> {
            let r = report(c, s);
            let found = decide(&r, &Held::default());
            found.iter().map(|x| (x.code, x.resource)).collect()
        };
        // The disk under it is a real one, and may be full.
        let none = Settings {
            min_free_disk_bytes: Some(1),
            ..Settings::default()
        };
        assert_eq!(codes(c.clone(), &none), [("CAPACITY_UNKNOWN", "memory")]);
        // A budget somebody set does not make the measurement known.
        let mut set = none.clone();
        set.budget[1] = Some(GIB);
        assert_eq!(codes(c, &set), [("CAPACITY_UNKNOWN", "memory")]);

        f.put("proc/self/cgroup", "5:memory:/x\n0::/box/run\n");
        let c = f.look();
        assert_eq!(c.cgroup_version, "1");
        assert_eq!((c.cpu_milli.effective, c.pids.effective), (None, None));
        f.put("proc/self/cgroup", "0::/../elsewhere\n");
        assert_eq!(f.look().memory_bytes.effective, None);
        assert_eq!(f.look().cpu_milli.host, Some(8000));
        let gone = disk("x", Path::new("/nowhere/at/all"));
        assert_eq!((gone.total_bytes, gone.available_bytes), (None, None));
    }

    fn report(capacity: Capacity, s: &Settings) -> Report {
        Report {
            measured_ms: 1,
            cpu_used_milli: None,
            policy: Policy::resolve(s, &capacity, Some(2)),
            capacity,
            containment: "DEGRADED".into(),
            enforceable: false,
            enforcement_missing: Vec::new(),
        }
    }

    fn plenty() -> Capacity {
        let level = |n: u64, free: u64| Level {
            host: Some(2 * n),
            limit: Some(n),
            effective: Some(n),
            used: Some(n - free),
            available: Some(free),
        };
        Capacity {
            cpu_milli: level(8000, 8000),
            memory_bytes: level(16 * GIB, 14 * GIB),
            pids: level(4000, 3900),
            disks: vec![Disk {
                name: "workspaces".into(),
                total_bytes: Some(100 * GIB),
                available_bytes: Some(50 * GIB),
            }],
            cgroup_version: "2".into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_policy_follows_the_capacity_and_keeps_a_reserve() {
        let p = Policy::resolve(&Settings::default(), &plenty(), Some(1));
        assert_eq!(p.reserve, [Some(2000), Some(4 * GIB), Some(1000)]);
        assert_eq!(p.budget, [Some(6000), Some(12 * GIB), Some(3000)]);
        assert_eq!(p.attempt, [Some(1500), Some(3 * GIB), Some(750)]);
        assert_eq!(p.min_free_disk_bytes, [Some(5 * GIB)]);
        let same = Policy::resolve(&Settings::default(), &plenty(), Some(1));
        assert_eq!(p.revision, same.revision);
        let mut s = Settings::default();
        s.budget[1] = Some(100 * GIB);
        s.attempt[1] = Some(GIB);
        let other = Policy::resolve(&s, &plenty(), Some(1));
        assert_eq!(other.budget[1], Some(12 * GIB), "never into the reserve");
        assert_eq!(other.attempt[1], Some(GIB));
        assert_ne!(p.revision, other.revision);
    }

    #[test]
    fn a_setting_that_makes_no_sense_is_refused() {
        let with = |name: &'static str, value: &'static str| {
            Settings::from(|n| (n == name).then(|| value.to_string()))
        };
        assert_eq!(with("OTHER", "x").unwrap(), Settings::default());
        assert_eq!(
            with("AHQ_ATTEMPT_MEMORY_MB", "2").unwrap().attempt[1],
            Some(2 * MIB)
        );
        assert!(
            with("AHQ_RESOURCE_ENFORCEMENT", "required")
                .unwrap()
                .enforcement_required
        );
        for (name, value) in [
            ("AHQ_ATTEMPT_MEMORY_MB", "lots"),
            ("AHQ_BUDGET_PIDS", "0"),
            ("AHQ_RESERVE_CPU_MILLI", "-1"),
            ("AHQ_RESOURCE_ENFORCEMENT", "sometimes"),
        ] {
            assert!(with(name, value).unwrap_err().contains(name));
        }
    }

    /// T06 to T10 on the decision itself.
    #[test]
    fn every_shortage_has_its_own_reason() {
        let base = report(plenty(), &Settings::default());
        let codes = |r: &Report, h: &Held| -> Vec<&str> {
            decide(r, h).into_iter().map(|x| x.code).collect()
        };
        let idle = Held::default();
        assert!(codes(&base, &idle).is_empty());
        let full = Held { slots: 2, ..idle };
        assert_eq!(codes(&base, &full), [SLOT_EXHAUSTED]);
        let stuck = Held {
            unresolved: 1,
            ..full
        };
        assert_eq!(codes(&base, &stuck), [UNRESOLVED_EXECUTION]);

        let holding = |a: Amounts| Held {
            slots: 1,
            amounts: a,
            used: a,
            unresolved: 0,
        };
        let none = Amounts::default();
        let cpu = holding(Amounts {
            cpu_milli: 4501,
            ..none
        });
        assert_eq!(codes(&base, &cpu), ["CPU_CAPACITY_INSUFFICIENT"]);
        let mem = holding(Amounts {
            memory_bytes: 9 * GIB + 1,
            ..none
        });
        assert_eq!(codes(&base, &mem), ["MEMORY_CAPACITY_INSUFFICIENT"]);
        let pids = holding(Amounts { pids: 2251, ..none });
        assert_eq!(codes(&base, &pids), ["PID_CAPACITY_INSUFFICIENT"]);
        let fits = Amounts {
            cpu_milli: 4500,
            memory_bytes: 9 * GIB,
            pids: 2250,
        };
        assert!(codes(&base, &holding(fits)).is_empty());

        // In use by somebody else, although nothing is reserved.
        let mut r = base.clone();
        r.capacity.memory_bytes.available = Some(7 * GIB - 1);
        let found = decide(&r, &idle);
        assert_eq!(found[0].code, "MEMORY_CAPACITY_INSUFFICIENT");
        assert_eq!(
            (found[0].needed, found[0].available),
            (Some(3 * GIB), Some(3 * GIB - 1))
        );
        // Promised and not used yet.
        r.capacity.memory_bytes.available = Some(9 * GIB);
        let promised = Amounts {
            memory_bytes: 3 * GIB,
            ..none
        };
        assert!(codes(&r, &holding(promised)).is_empty());
        let unused = Held {
            used: none,
            ..holding(promised)
        };
        assert_eq!(codes(&r, &unused), ["MEMORY_CAPACITY_INSUFFICIENT"]);

        let mut r = base.clone();
        r.capacity.disks[0].available_bytes = Some(5 * GIB - 1);
        assert_eq!(codes(&r, &idle), ["DISK_PRESSURE"]);
        r.capacity.disks[0].available_bytes = None;
        assert_eq!(codes(&r, &idle), ["CAPACITY_UNKNOWN"]);
        let mut r = base.clone();
        r.capacity.pressure.memory = Some(5001);
        assert_eq!(codes(&r, &idle), ["MEMORY_PRESSURE"]);
        let mut r = base.clone();
        r.containment = "UNVERIFIED".into();
        assert_eq!(codes(&r, &idle), ["CONTAINMENT_UNVERIFIED"]);
        let mut r = base;
        r.policy.enforcement_required = true;
        assert_eq!(codes(&r, &idle), ["LIMITS_NOT_ENFORCEABLE"]);
        r.enforceable = true;
        assert!(codes(&r, &idle).is_empty());
    }

    #[test]
    fn kernel_files_are_read_as_they_are() {
        assert_eq!(keyed("low 0\noom_kill 3\n", "oom_kill"), Some(3));
        assert_eq!(keyed("low 0\n", "oom"), None);
        let text = "some avg10=20.75 avg60=5.49 avg300=4.95 total=5\nfull avg10=1.00 total=1\n";
        assert_eq!(pressure_of(text), Some(2075));
        assert_eq!(pressure_of("full avg10=1.00"), None);
    }
}
