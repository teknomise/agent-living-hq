//! Which living processes belong to which execution (R4).
//!
//! The Executor is one process shared by several executions. It is made the *child subreaper* of
//! everything it starts: a descendant whose parent ends is re-parented to the Executor, never to
//! init. So, while the Executor lives, every living descendant of every execution is found below
//! the Executor in one `/proc` snapshot, whether it called `setsid`, was double-forked, or lost its
//! parent before anybody looked.
//!
//! Finding a process is not the same as knowing whose it is. A process belongs to an execution when
//!
//! * it is that execution's root, or was already seen as its process (pid + start time);
//! * its parent belongs to it;
//! * it is an orphan whose environment carries the execution's token; or
//! * it is an orphan still in the root's session.
//!
//! An orphan none of this holds for is `unattributed`. It is never signalled, and it keeps every
//! execution that was already running when it started from being called clean.
//!
//! What this does NOT cover (E04.02 / E04.05): work handed to a process outside the Executor (a
//! system daemon, `at`, a container engine), a program that hides on purpose (a forged token), and
//! anything after the Executor itself is gone. Only a verified cgroup boundary could cover those.

use crate::procfs::{self, ProcError, ProcInfo};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// Environment variable every process of an execution inherits.
pub const TOKEN_VAR: &str = "AHQ_EXECUTION_TOKEN";

const SWEEP_PAUSE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone)]
struct Root {
    token: String,
    /// `None` between the fork and the first look at `/proc`.
    starttime: Option<u64>,
}

#[derive(Default)]
struct State {
    /// By pid of the direct child. Only its handle may reap it.
    roots: HashMap<u32, Root>,
    /// Every living process attributed so far, by (pid, start time).
    owners: HashMap<(u32, u64), String>,
}

impl State {
    /// The execution whose direct child this very process is.
    fn root_at(&self, p: &ProcInfo) -> Option<&Root> {
        self.roots
            .get(&p.pid)
            .filter(|r| r.starttime.is_none_or(|t| t == p.starttime))
    }
}

static BUSY: AtomicBool = AtomicBool::new(false);
static SWEEPING: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Living processes of one execution, and orphans that might be.
#[derive(Debug, Clone, Default)]
pub struct Survey {
    pub owned: Vec<ProcInfo>,
    pub unattributed: Vec<ProcInfo>,
}

impl Survey {
    /// Nothing that is, or could be, a running process of the execution.
    pub fn is_clear(&self) -> bool {
        !self.owned.iter().any(ProcInfo::is_active) && self.unattributed.is_empty()
    }
}

/// Membership of one execution. Dropping it forgets the execution, not its processes.
#[derive(Debug)]
pub struct Ownership {
    token: String,
    root_pid: u32,
    root_starttime: u64,
}

fn become_subreaper() -> io::Result<()> {
    // SAFETY: plain prctl on the calling process; idempotent and process-wide.
    if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1 as libc::c_ulong) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// What every token of this process starts with. The Executor sets it to its ledger and its own
/// instance, so that what is left of an earlier one can be told from what belongs to somebody else.
static SCOPE: OnceLock<String> = OnceLock::new();

pub fn set_scope(scope: &str) {
    let _ = SCOPE.set(scope.to_string());
}

fn new_token() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{}{}-{nanos:x}-{}",
        SCOPE.get().map_or("", String::as_str),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

impl Ownership {
    /// Start a direct child. `spawn` gets the token to put into the child's environment and returns
    /// the child and its pid. Orphans are not reaped meanwhile, so a child that ends at once is left
    /// to its handle. Without the subreaper nothing is started.
    pub fn spawn<T>(spawn: impl FnOnce(&str) -> io::Result<(T, u32)>) -> io::Result<(T, Self)> {
        become_subreaper()?;
        let token = new_token();
        let mut s = state();
        let (child, root_pid) = spawn(&token)?;
        s.roots.insert(
            root_pid,
            Root {
                token: token.clone(),
                starttime: None,
            },
        );
        BUSY.store(true, Ordering::SeqCst);
        Ok((
            child,
            Self {
                token,
                root_pid,
                root_starttime: 0,
            },
        ))
    }

    /// The root's identity is known from now on: a reused pid is no longer mistaken for it.
    pub fn confirm(&mut self, starttime: u64) {
        self.root_starttime = starttime;
        let mut s = state();
        if let Some(root) = s.roots.get_mut(&self.root_pid) {
            root.starttime = Some(starttime);
        }
        s.owners
            .insert((self.root_pid, starttime), self.token.clone());
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// Look at every process below this Executor now.
    pub fn survey(&self) -> Result<Survey, ProcError> {
        let seen = look(&mut state())?;
        let mut out = Survey::default();
        for (p, owner) in seen {
            match owner {
                Some(token) if token == self.token => out.owned.push(p),
                Some(_) => {}
                None if p.is_active() && p.starttime >= self.root_starttime => {
                    out.unattributed.push(p)
                }
                None => {}
            }
        }
        out.owned.sort_by_key(|p| p.pid);
        Ok(out)
    }
}

/// How far "all processes are gone" can be trusted (E04.02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Containment {
    /// A kernel boundary the runtime cannot leave.
    Verified,
    /// Every descendant is tracked while this Executor lives. Work handed to a process outside it,
    /// or hidden on purpose, is not seen.
    Degraded,
    /// Not even that: nothing may be called stopped.
    Unverified,
}

impl Containment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "VERIFIED",
            Self::Degraded => "DEGRADED",
            Self::Unverified => "UNVERIFIED",
        }
    }
}

/// What this Executor found about its own means. Facts, not settings.
#[derive(Debug, Clone, Copy)]
pub struct Means {
    pub subreaper: bool,
    pub sweeper: bool,
    pub proc_readable: bool,
    /// The host has one cgroup v2 hierarchy.
    pub cgroup_v2: bool,
    /// The Executor's own cgroup was handed to its (non-root) user.
    pub cgroup_delegated: bool,
    /// Each execution runs in a cgroup of its own, and as a user who cannot move it out again.
    pub cgroup_boundary: bool,
}

impl Means {
    pub fn level(&self) -> Containment {
        if !(self.subreaper && self.sweeper && self.proc_readable) {
            Containment::Unverified
        } else if self.cgroup_boundary {
            Containment::Verified
        } else {
            Containment::Degraded
        }
    }

    /// Why it is not VERIFIED.
    pub fn missing(&self) -> Vec<&'static str> {
        [
            (self.subreaper, "NO_CHILD_SUBREAPER"),
            (self.sweeper, "NO_SWEEPER"),
            (self.proc_readable, "PROC_NOT_READABLE"),
            (self.cgroup_v2, "NO_CGROUP_V2"),
            (self.cgroup_delegated, "CGROUP_NOT_DELEGATED"),
            (self.cgroup_boundary, "NO_CGROUP_BOUNDARY"),
        ]
        .into_iter()
        .filter_map(|(there, code)| (!there).then_some(code))
        .collect()
    }

    /// Looks only; it creates and changes nothing. A boundary is never claimed here: using one needs
    /// a delegated cgroup and a separate user for the runtime, which only an administrator can give.
    pub fn probe() -> Self {
        use std::os::unix::fs::MetadataExt;
        let mut on: libc::c_int = 0;
        // SAFETY: writes one int into `on`.
        let asked = unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut on as *mut _) };
        let root = std::path::Path::new("/sys/fs/cgroup");
        let own = crate::a09_procfs::cgroup_path_of(std::process::id()).unwrap_or_default();
        // SAFETY: no arguments, cannot fail.
        let me = unsafe { libc::geteuid() };
        let owned_by_me = |p: &std::path::Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == me);
        let dir = root.join(own.trim_start_matches('/'));
        Self {
            subreaper: asked == 0 && on == 1,
            sweeper: SWEEPING.load(Ordering::SeqCst),
            proc_readable: procfs::read_stat(std::process::id()).is_ok()
                && procfs::all_processes().is_ok(),
            cgroup_v2: root.join("cgroup.controllers").is_file(),
            cgroup_delegated: me != 0 && !own.is_empty() && owned_by_me(&dir),
            cgroup_boundary: false,
        }
    }
}

/// Every living process on this host that carries an execution token, by token. Also those that are
/// not below this Executor any more: what an earlier Executor left behind. For looking only.
pub fn by_token() -> Result<HashMap<String, Vec<ProcInfo>>, ProcError> {
    let mut out: HashMap<String, Vec<ProcInfo>> = HashMap::new();
    // SAFETY: no arguments, cannot fail.
    let me = unsafe { libc::geteuid() };
    for p in procfs::all_processes()? {
        use std::os::unix::fs::MetadataExt;
        let mine = std::fs::metadata(format!("/proc/{}", p.pid)).is_ok_and(|m| m.uid() == me);
        if !mine || !p.is_active() {
            continue;
        }
        if let Some(token) = token_of(p.pid) {
            out.entry(token).or_default().push(p);
        }
    }
    Ok(out)
}

impl Drop for Ownership {
    fn drop(&mut self) {
        let mut s = state();
        s.owners.retain(|_, token| *token != self.token);
        if s.roots
            .get(&self.root_pid)
            .is_some_and(|r| r.token == self.token)
        {
            s.roots.remove(&self.root_pid);
        }
    }
}

/// Keep attributing processes while they still have a parent, and reap adopted orphans. For the
/// Executor only: it has no children besides its executions, so every other zombie is an orphan's.
pub fn start_sweeper() -> io::Result<()> {
    become_subreaper()?;
    if SWEEPING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("containment".into())
        .spawn(|| loop {
            std::thread::sleep(SWEEP_PAUSE);
            if !BUSY.swap(false, Ordering::SeqCst) {
                continue;
            }
            // An unreadable table says nothing; look again.
            if look(&mut state()).map_or(true, |seen| !seen.is_empty()) {
                BUSY.store(true, Ordering::SeqCst);
            }
        })
        .map(|_| ())
}

/// One snapshot. A process whose parent ended between two reads would look unrelated, so its
/// parent is read again.
fn snapshot() -> Result<HashMap<u32, ProcInfo>, ProcError> {
    let mut all: HashMap<u32, ProcInfo> = procfs::all_processes()?
        .into_iter()
        .map(|p| (p.pid, p))
        .collect();
    for _ in 0..5 {
        let lost: Vec<ProcInfo> = all
            .values()
            .filter(|p| p.ppid != 0 && !all.contains_key(&p.ppid))
            .cloned()
            .collect();
        let mut changed = false;
        for p in lost {
            match procfs::read_stat_optional(p.pid)? {
                None => {
                    all.remove(&p.pid);
                    changed = true;
                }
                Some(now) => {
                    if let Some(parent) = procfs::read_stat_optional(now.ppid)? {
                        all.insert(parent.pid, parent);
                        changed = true;
                    }
                    all.insert(now.pid, now);
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(all)
}

fn token_of(pid: u32) -> Option<String> {
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    env.split(|b| *b == 0).find_map(|entry| {
        let value = entry
            .strip_prefix(TOKEN_VAR.as_bytes())?
            .strip_prefix(b"=")?;
        String::from_utf8(value.to_vec())
            .ok()
            .filter(|t| !t.is_empty())
    })
}

/// Every process below `me`, with the execution it belongs to (`None` = unattributed). Pure, except
/// that `token_of` is asked for orphans.
fn attribute(
    all: &HashMap<u32, ProcInfo>,
    me: u32,
    s: &State,
    token_of: impl Fn(u32) -> Option<String>,
) -> Vec<(ProcInfo, Option<String>)> {
    let mut children: HashMap<u32, Vec<&ProcInfo>> = HashMap::new();
    for p in all.values().filter(|p| p.pid != me) {
        children.entry(p.ppid).or_default().push(p);
    }
    let mut out = Vec::new();
    let mut todo: Vec<(&ProcInfo, Option<String>)> = children
        .get(&me)
        .into_iter()
        .flatten()
        .map(|p| (*p, None))
        .collect();
    while let Some((p, parent)) = todo.pop() {
        let root = s.root_at(p);
        // A session number stays taken while the session has members, unless its leader was
        // replaced by a later process of the same number.
        let session = || {
            let sid = u32::try_from(p.session).ok()?;
            let root = s.roots.get(&sid)?;
            let start = root.starttime.filter(|t| *t <= p.starttime)?;
            let same = all.get(&sid).is_none_or(|leader| leader.starttime == start);
            same.then_some(root)
        };
        let owner = root
            .map(|r| r.token.clone())
            .or_else(|| s.owners.get(&(p.pid, p.starttime)).cloned())
            .or(parent)
            .or_else(|| token_of(p.pid))
            .or_else(|| session().map(|r| r.token.clone()));
        for child in children.get(&p.pid).into_iter().flatten() {
            todo.push((child, owner.clone()));
        }
        out.push((p.clone(), owner));
    }
    out
}

/// Snapshot, attribute, remember, reap. One at a time: a snapshot older than a new execution must
/// not decide about it.
fn look(s: &mut State) -> Result<Vec<(ProcInfo, Option<String>)>, ProcError> {
    let me = std::process::id();
    let seen = attribute(&snapshot()?, me, s, token_of);
    // Whoever is gone stays gone: keep only identities that are still there.
    s.owners = seen
        .iter()
        .filter_map(|(p, owner)| Some(((p.pid, p.starttime), owner.clone()?)))
        .collect();
    for (p, owner) in &seen {
        let adopted = p.ppid == me && s.root_at(p).is_none();
        if p.is_zombie() && adopted && (owner.is_some() || SWEEPING.load(Ordering::SeqCst)) {
            // SAFETY: an adopted orphan has no handle anywhere, so nobody else waits for it.
            unsafe { libc::waitpid(p.pid as i32, std::ptr::null_mut(), libc::WNOHANG) };
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 100;

    fn p(pid: u32, ppid: u32, session: i32, starttime: u64) -> (u32, ProcInfo) {
        (
            pid,
            ProcInfo {
                pid,
                state: 'S',
                ppid,
                pgrp: session,
                session,
                starttime,
            },
        )
    }

    fn two_roots() -> State {
        let mut s = State::default();
        for (pid, token) in [(200, "a"), (300, "b")] {
            s.roots.insert(
                pid,
                Root {
                    token: token.into(),
                    starttime: Some(10),
                },
            );
        }
        s
    }

    fn owner_of(all: &[(u32, ProcInfo)], s: &State, pid: u32) -> Option<Option<String>> {
        attribute(&all.iter().cloned().collect(), ME, s, |pid| {
            (pid == 777).then(|| "a".to_string())
        })
        .into_iter()
        .find(|(p, _)| p.pid == pid)
        .map(|(_, o)| o)
    }

    #[test]
    fn a_process_belongs_to_the_execution_it_descends_from() {
        let all = [
            p(ME, 1, 1, 1),
            p(200, ME, 200, 10),
            p(300, ME, 300, 10),
            p(201, 200, 999, 11), // left the session
            p(202, 201, 999, 12),
            p(301, 300, 300, 11),
            p(50, 1, 50, 11), // not below the Executor
        ];
        let s = two_roots();
        assert_eq!(owner_of(&all, &s, 202), Some(Some("a".into())));
        assert_eq!(owner_of(&all, &s, 301), Some(Some("b".into())));
        assert_eq!(owner_of(&all, &s, 50), None);
    }

    #[test]
    fn an_orphan_is_attributed_by_identity_token_or_session_and_never_guessed() {
        let mut s = two_roots();
        s.owners.insert((500, 20), "b".into());
        let all = [
            p(ME, 1, 1, 1),
            p(500, ME, 500, 20), // seen before
            p(777, ME, 777, 20), // carries a's token
            p(600, ME, 300, 20), // still in b's session
            p(700, ME, 700, 20), // nothing known
            p(701, 700, 700, 21),
        ];
        assert_eq!(owner_of(&all, &s, 500), Some(Some("b".into())));
        assert_eq!(owner_of(&all, &s, 777), Some(Some("a".into())));
        assert_eq!(owner_of(&all, &s, 600), Some(Some("b".into())));
        assert_eq!(owner_of(&all, &s, 700), Some(None));
        assert_eq!(owner_of(&all, &s, 701), Some(None));
    }

    #[test]
    fn containment_is_never_called_better_than_its_means() {
        let all = Means {
            subreaper: true,
            sweeper: true,
            proc_readable: true,
            cgroup_v2: true,
            cgroup_delegated: true,
            cgroup_boundary: true,
        };
        assert_eq!(all.level(), Containment::Verified);
        assert!(all.missing().is_empty());
        // Delegation alone is no boundary.
        let mut m = all;
        m.cgroup_boundary = false;
        assert_eq!(m.level(), Containment::Degraded);
        assert_eq!(m.missing(), ["NO_CGROUP_BOUNDARY"]);
        for broken in [
            |m: &mut Means| m.subreaper = false,
            |m: &mut Means| m.sweeper = false,
            |m: &mut Means| m.proc_readable = false,
        ] {
            let mut m = all;
            broken(&mut m);
            assert_eq!(m.level(), Containment::Unverified, "even with a boundary");
        }
        assert_ne!(Means::probe().level(), Containment::Verified);
    }

    #[test]
    fn a_reused_pid_is_another_process() {
        let mut s = two_roots();
        s.owners.insert((500, 20), "b".into());
        let all = [
            p(ME, 1, 1, 1),
            p(200, ME, 200, 99), // a's root pid, later start
            p(500, ME, 500, 99),
        ];
        assert_eq!(owner_of(&all, &s, 500), Some(None));
        assert_eq!(owner_of(&all, &s, 200), Some(None));
    }
}
