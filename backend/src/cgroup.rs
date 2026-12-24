//! Limits the kernel enforces, one cgroup v2 per execution (E04.05).
//!
//! Only used when an administrator handed the Executor its own cgroup (`Delegate=yes`, not root).
//! Nothing here creates that permission or works around its absence. That a directory exists proves
//! nothing: limits are read back, the runtime's membership is read from `/proc`, and `prove` tries
//! once at the start whether the kernel really holds a process to its limits.
//!
//! The runtime enters its cgroup before its program starts: the Executor starts itself with
//! `ENTER_ARG`, which joins the cgroup, checks that, and only then becomes the runtime.
//!
//! The runtime has the same user as the Executor, so it could move itself out again. The limits are
//! therefore no containment: that also needs a user of its own for the runtime.

use crate::resources::{keyed, pressure_of, Amounts};
use serde_json::{json, Value};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const ENTER_ARG: &str = "--ahq-enter-cgroup";
/// Exit code of a start that did not get into its cgroup. The program was never started.
pub const NOT_ENTERED: i32 = 125;

const PREFIX: &str = "ahq-exec-";
const NEEDED: [&str; 3] = ["cpu", "memory", "pids"];

/// The delegated cgroup of this Executor.
#[derive(Debug, Clone)]
pub struct Cgroups {
    base: PathBuf,
}

/// The cgroup of one execution.
#[derive(Debug, Clone)]
pub struct Group {
    dir: PathBuf,
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    std::fs::write(path, value).map_err(|e| format!("{} = {value}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map(|t| t.trim().to_string())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The kernel may take a value and keep another.
fn sticks(path: &Path, wanted: &str) -> Result<(), String> {
    let now = read(path)?;
    if now == wanted {
        return Ok(());
    }
    Err(format!(
        "{}: {wanted} was set, {now} is there",
        path.display()
    ))
}

/// Whether a directory is in a cgroup v2 file system, and not just called so.
fn is_cgroup2(dir: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` ends with a zero byte and `s` is filled in by the call.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        libc::statfs(path.as_ptr(), &mut s) == 0 && s.f_type == libc::CGROUP2_SUPER_MAGIC
    }
}

/// Path of the cgroup v2 a process is in, as `/proc` names it.
fn membership(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    Some(line.to_string())
}

impl Cgroups {
    /// Take the delegated cgroup into use, or say what is missing. `own`: the directory of the
    /// cgroup this Executor was started in.
    pub fn take(own: &Path) -> Result<Self, Vec<String>> {
        if !is_cgroup2(own) {
            return Err(vec!["NO_CGROUP_V2".into()]);
        }
        // SAFETY: no arguments, cannot fail.
        let me = unsafe { libc::geteuid() };
        let mine = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == me);
        let files = ["cgroup.procs", "cgroup.subtree_control"];
        if me == 0 || !mine(own) || !files.iter().all(|f| mine(&own.join(f))) {
            return Err(vec!["CGROUP_NOT_DELEGATED".into()]);
        }
        let there = read(&own.join("cgroup.controllers")).unwrap_or_default();
        let missing: Vec<String> = NEEDED
            .iter()
            .filter(|c| !there.split_whitespace().any(|t| t == **c))
            .map(|c| format!("NO_{}_CONTROLLER", c.to_uppercase()))
            .collect();
        if !missing.is_empty() {
            return Err(missing);
        }
        let failed = |e: String| vec![format!("CGROUP_SETUP_FAILED: {e}")];
        // A cgroup that passes controllers on may hold no process itself.
        let home = own.join("ahq-supervisor");
        if !home.is_dir() {
            std::fs::create_dir(&home).map_err(|e| failed(e.to_string()))?;
        }
        write(&home.join("cgroup.procs"), "0").map_err(failed)?;
        write(&own.join("cgroup.subtree_control"), "+cpu +memory +pids").map_err(failed)?;
        let groups = Self {
            base: own.to_path_buf(),
        };
        groups.sweep();
        prove(&groups).map_err(|e| vec![format!("LIMITS_NOT_PROVEN: {e}")])?;
        Ok(groups)
    }

    /// Remove what earlier executions left empty. One that still has processes cannot be removed;
    /// it is left alone.
    fn sweep(&self) {
        for entry in std::fs::read_dir(&self.base)
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_string_lossy().starts_with(PREFIX) {
                let _ = std::fs::remove_dir(entry.path());
            }
        }
    }

    /// Make a cgroup with these limits. On any doubt there is none, and nothing is left behind.
    pub fn create(&self, name: &str, a: &Amounts) -> Result<Group, String> {
        let safe = |c: char| c.is_ascii_alphanumeric() || c == '-';
        if name.is_empty() || !name.chars().all(safe) {
            return Err(format!("not a name for a cgroup: {name:?}"));
        }
        let group = Group {
            dir: self.base.join(format!("{PREFIX}{name}")),
        };
        std::fs::create_dir(&group.dir).map_err(|e| format!("{}: {e}", group.dir.display()))?;
        if let Err(e) = group.limit(a) {
            let _ = std::fs::remove_dir(&group.dir);
            return Err(e);
        }
        Ok(group)
    }
}

impl Group {
    /// Set the limits and read them back.
    fn limit(&self, a: &Amounts) -> Result<(), String> {
        // Pages, as the kernel rounds.
        let memory = a.memory_bytes / 4096 * 4096;
        let cpu = format!("{} 100000", (a.cpu_milli * 100).max(1000));
        let mut wanted = vec![
            ("cpu.max", cpu),
            ("memory.max", memory.to_string()),
            ("memory.oom.group", "1".to_string()),
            ("pids.max", a.pids.to_string()),
        ];
        // Without this the limit on memory is only a push into swap.
        if self.dir.join("memory.swap.max").exists() {
            wanted.push(("memory.swap.max", "0".to_string()));
        }
        for (file, value) in &wanted {
            let path = self.dir.join(file);
            write(&path, value)?;
            sticks(&path, value)?;
        }
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn holds(&self, pid: u32) -> bool {
        let name = self.dir.file_name().unwrap_or_default().to_string_lossy();
        membership(pid).is_some_and(|m| m.ends_with(&format!("/{name}")))
    }

    /// Wait until the process that was started for this cgroup is in it.
    pub fn wait_for(&self, pid: u32, bound: Duration) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < bound {
            if self.holds(pid) {
                return true;
            }
            if membership(pid).is_none() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Any living process in it, at any depth. Unreadable counts as yes.
    pub fn populated(&self) -> bool {
        match read(&self.dir.join("cgroup.events")) {
            Ok(text) => keyed(&text, "populated") != Some(0),
            Err(_) => self.dir.exists(),
        }
    }

    /// End everything in it. It holds processes of this execution only.
    pub fn kill(&self) -> Result<(), String> {
        write(&self.dir.join("cgroup.kill"), "1")
    }

    /// Once nothing is in it. True when it is gone.
    pub fn remove(&self) -> bool {
        let _ = std::fs::remove_dir(&self.dir);
        !self.dir.exists()
    }

    /// Consumption, as the kernel counts it for this cgroup alone.
    pub fn usage(&self) -> Value {
        let text = |f: &str| read(&self.dir.join(f)).unwrap_or_default();
        let number = |f: &str| text(f).parse::<u64>().ok();
        let events = text("memory.events");
        json!({
            "source": "cgroup",
            "cpu_time_us": keyed(&text("cpu.stat"), "usage_usec"),
            "cpu_throttled_us": keyed(&text("cpu.stat"), "throttled_usec"),
            "memory_bytes": number("memory.current"),
            "memory_peak_bytes": number("memory.peak"),
            "pids": number("pids.current"),
            "oom_kills": keyed(&events, "oom_kill"),
            "pids_refused": keyed(&text("pids.events"), "max"),
            "pressure": {
                "cpu": pressure_of(&text("cpu.pressure")),
                "memory": pressure_of(&text("memory.pressure")),
                "io": pressure_of(&text("io.pressure")),
            },
        })
    }
}

/// The arguments that start `exe args` inside the cgroup, for this very program.
pub fn entering(group: &Group, exe: &str, args: &[&str]) -> Vec<String> {
    let mut out = vec![
        ENTER_ARG.to_string(),
        group.dir.to_string_lossy().into_owned(),
        exe.to_string(),
    ];
    out.extend(args.iter().map(|a| a.to_string()));
    out
}

/// Called first thing in `main`: when this process was started to enter a cgroup, it does that and
/// becomes the program, or ends. Otherwise it returns.
pub fn enter_if_asked() {
    use std::os::unix::process::CommandExt;
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != ENTER_ARG) {
        return;
    }
    let (Some(dir), Some(exe)) = (args.next(), args.next()) else {
        std::process::exit(NOT_ENTERED);
    };
    let group = Group {
        dir: PathBuf::from(dir),
    };
    let entered = write(&group.dir.join("cgroup.procs"), "0").and_then(|()| {
        match group.holds(std::process::id()) {
            true => Ok(()),
            false => Err("not a member after joining".into()),
        }
    });
    if let Err(e) = entered {
        eprintln!("[agent-hq-executor] cgroup not entered: {e}");
        std::process::exit(NOT_ENTERED);
    }
    let e = Command::new(&exe).args(args).exec();
    eprintln!("[agent-hq-executor] {}: {e}", exe.to_string_lossy());
    std::process::exit(127);
}

/// Try each limit once on a small helper of our own: too many processes, too much memory (64 MiB in
/// a cgroup that has 16), too much CPU. Bounded; it takes about a second.
fn prove(groups: &Cgroups) -> Result<(), String> {
    let small = Amounts {
        cpu_milli: 100,
        memory_bytes: 16 << 20,
        pids: 4,
    };
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let run = |name: &str, script: &str, ok: &dyn Fn(&Group) -> bool| -> Result<(), String> {
        let group = groups.create(&format!("probe-{name}-{}", std::process::id()), &small)?;
        let spawned = Command::new(&me)
            .args(entering(&group, "/bin/sh", &["-c", script]))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let seen = match spawned {
            Err(e) => Err(e.to_string()),
            Ok(mut child) => {
                let t0 = Instant::now();
                let mut seen = false;
                while !seen && t0.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(20));
                    seen = ok(&group);
                }
                let _ = group.kill();
                let _ = child.kill();
                let _ = child.wait();
                seen.then_some(())
                    .ok_or_else(|| format!("the {name} limit was not seen to hold"))
            }
        };
        let t0 = Instant::now();
        while !group.remove() && t0.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        seen
    };
    let events = |g: &Group, file: &str, key: &str| {
        keyed(&read(&g.dir.join(file)).unwrap_or_default(), key).unwrap_or(0) > 0
    };
    run(
        "pids",
        "for i in 1 2 3 4 5 6 7 8; do sleep 1 & done; wait",
        &|g| events(g, "pids.events", "max"),
    )?;
    run("memory", "head -c 67108864 /dev/zero | tail -n 1", &|g| {
        events(g, "memory.events", "oom_kill")
    })?;
    run("cpu", "while :; do :; done", &|g| {
        events(g, "cpu.stat", "nr_throttled")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ahq-cg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const SOME: Amounts = Amounts {
        cpu_milli: 1500,
        memory_bytes: (64 << 20) + 5,
        pids: 40,
    };

    /// A directory that looks like a cgroup, with every file in it, is not one.
    #[test]
    fn a_directory_is_no_proof_of_a_cgroup() {
        let d = dir("fake");
        std::fs::write(d.join("cgroup.controllers"), "cpu memory pids").unwrap();
        std::fs::write(d.join("cgroup.procs"), "").unwrap();
        std::fs::write(d.join("cgroup.subtree_control"), "").unwrap();
        assert_eq!(Cgroups::take(&d).unwrap_err(), ["NO_CGROUP_V2"]);
        assert_eq!(
            std::fs::read_dir(&d).unwrap().count(),
            3,
            "changed something"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// In a container or on a host without delegation: said, and nothing is tried.
    #[test]
    fn a_cgroup_of_somebody_else_is_not_taken() {
        let real = Path::new("/sys/fs/cgroup");
        if is_cgroup2(real) && std::fs::metadata(real).is_ok_and(|m| m.uid() == 0) {
            assert_eq!(Cgroups::take(real).unwrap_err(), ["CGROUP_NOT_DELEGATED"]);
        }
    }

    #[test]
    fn a_limit_that_does_not_stick_is_no_limit() {
        let d = dir("limit");
        let g = Group { dir: d.clone() };
        g.limit(&SOME).unwrap();
        assert_eq!(read(&d.join("cpu.max")).unwrap(), "150000 100000");
        assert_eq!(
            read(&d.join("memory.max")).unwrap(),
            (64u64 << 20).to_string()
        );
        assert_eq!(read(&d.join("pids.max")).unwrap(), "40");
        assert!(sticks(&d.join("pids.max"), "41")
            .unwrap_err()
            .contains("40 is there"));
        std::fs::remove_file(d.join("pids.max")).unwrap();
        std::fs::create_dir(d.join("pids.max")).unwrap();
        assert!(g.limit(&SOME).unwrap_err().contains("pids.max"));
        // Refused; what was made for it is removed again.
        let groups = Cgroups {
            base: d.join("gone"),
        };
        assert!(groups.create("x", &SOME).is_err());
        assert!(groups.create("../x", &SOME).unwrap_err().contains("name"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// T17: what is reported for one execution comes from its own files.
    #[test]
    fn usage_is_that_of_the_group_alone() {
        let (a, b) = (dir("ua"), dir("ub"));
        for (d, n) in [(&a, 1u64), (&b, 7)] {
            std::fs::write(d.join("memory.current"), (n * 100).to_string()).unwrap();
            std::fs::write(d.join("pids.current"), n.to_string()).unwrap();
            std::fs::write(d.join("cpu.stat"), format!("usage_usec {n}\n")).unwrap();
            std::fs::write(
                d.join("memory.events"),
                format!("oom 0\noom_kill {}\n", n / 7),
            )
            .unwrap();
        }
        let of = |d: &PathBuf| Group { dir: d.clone() }.usage();
        let (ua, ub) = (of(&a), of(&b));
        assert_eq!(
            (&ua["memory_bytes"], &ub["memory_bytes"]),
            (&json!(100), &json!(700))
        );
        assert_eq!((&ua["pids"], &ub["pids"]), (&json!(1), &json!(7)));
        assert_eq!((&ua["oom_kills"], &ub["oom_kills"]), (&json!(0), &json!(1)));
        assert_eq!(
            ua["memory_peak_bytes"],
            Value::Null,
            "not there is not zero"
        );
        for d in [a, b] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}
