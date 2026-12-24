use crate::cancellation::LifecycleState;
use crate::containment::{Ownership, Survey, TOKEN_VAR};
use crate::io::{PtyIo, TokioIo};
use crate::pidfd::{group_probe, PidFd, SignalError};
use crate::procfs::{self, ProcInfo};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtyPair, PtySize};
use std::ffi::OsStr;
use std::io;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::{Child, Command};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Tokio,
    Pty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectExit {
    pub success: bool,
    pub code: Option<i32>,
    pub signal: Option<String>,
}

fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        9 => "SIGKILL".to_string(),
        15 => "SIGTERM".to_string(),
        other => format!("SIG{other}"),
    }
}

pub enum RootHandle {
    Tokio(Child),
    Pty(Box<dyn portable_pty::Child + Send + Sync>),
}

impl RootHandle {
    pub fn pid(&self) -> Option<u32> {
        match self {
            RootHandle::Tokio(child) => child.id(),
            RootHandle::Pty(child) => child.process_id(),
        }
    }

    pub fn try_wait(&mut self) -> io::Result<Option<DirectExit>> {
        match self {
            RootHandle::Tokio(child) => match child.try_wait()? {
                Some(status) => {
                    use std::os::unix::process::ExitStatusExt;
                    Ok(Some(DirectExit {
                        success: status.success(),
                        code: status.code(),
                        signal: status.signal().map(signal_name),
                    }))
                }
                None => Ok(None),
            },
            RootHandle::Pty(child) => match child.try_wait()? {
                Some(status) => Ok(Some(DirectExit {
                    success: status.success(),
                    signal: status.signal().map(|s| s.to_string()),
                    code: match status.signal() {
                        Some(_) => None,
                        None => Some(status.exit_code() as i32),
                    },
                })),
                None => Ok(None),
            },
        }
    }

    pub fn kill_direct(&mut self) -> io::Result<()> {
        match self {
            RootHandle::Tokio(child) => child.start_kill(),
            RootHandle::Pty(child) => child.kill(),
        }
    }
}

/// Bounded synchronous reap used only on spawn-failure cleanup paths.
fn reap_handle_bounded(handle: &mut RootHandle, kill_first: bool, timeout: Duration) {
    if kill_first {
        let _ = handle.kill_direct();
    }
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match handle.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return,
        }
    }
}

/// The spawn stopped before any process existed. Every other spawn error leaves that open.
#[derive(Debug)]
struct NeverCreated(String);

impl std::fmt::Display for NeverCreated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NeverCreated {}

fn never_created(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, NeverCreated(why))
}

/// Whether a spawn error proves that no process was created.
pub fn is_never_created(err: &io::Error) -> bool {
    err.get_ref().is_some_and(|e| e.is::<NeverCreated>())
}

fn verify_posture(pid: u32) -> io::Result<(i32, i32, u64)> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match procfs::read_stat(pid) {
            Ok(info) => {
                if info.session == pid as i32 && info.pgrp == pid as i32 {
                    return Ok((info.pgrp, info.session, info.starttime));
                }
                if std::time::Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "spawn posture mismatch for pid {pid}: session={} pgrp={} (expected both == pid)",
                            info.session, info.pgrp
                        ),
                    ));
                }
            }
            Err(procfs::ProcError::NotFound(_)) => {
                if std::time::Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("spawned pid {pid} never appeared in /proc"),
                    ));
                }
            }
            Err(err) => return Err(err.into()),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Where a session is in its life, readable while somebody else works on it (E04.02): a stop holds
/// the session for up to half a minute, and it must not look like a runtime that hangs.
#[derive(Clone, Default)]
pub struct Progress(std::sync::Arc<std::sync::atomic::AtomicU8>);

impl Progress {
    /// `None`: nothing is being ended.
    pub fn ending(&self) -> Option<&'static str> {
        match self.0.load(std::sync::atomic::Ordering::SeqCst) {
            1 => Some("stopping"),
            2 => Some("force_stopping"),
            3 => Some("verifying_stop"),
            _ => None,
        }
    }
}

pub struct OwnedSession {
    pub root_pid: u32,
    pub pgid: i32,
    pub sid: i32,
    pub root_starttime: u64,
    pub transport: Transport,
    pub state: LifecycleState,
    progress: Progress,
    pub io_timeout: Duration,
    handle: RootHandle,
    // Retained as the pinned identity handle for the root. Signalling
    // still follows the full verify-then-signal procedure per member.
    #[allow(dead_code)]
    root_pidfd: Option<PidFd>,
    tokio_io: Option<TokioIo>,
    pty_io: Option<PtyIo>,
    pty_master: Option<Box<dyn MasterPty + Send>>,
    owner: Ownership,
    known_descendants: Vec<ProcInfo>,
    pub last_report: Option<crate::cancellation::CancellationReport>,
    pub(crate) io_end_cached: bool,
    pub(crate) io_joined_cached: bool,
}

impl OwnedSession {
    pub fn spawn_tokio<S: AsRef<OsStr>>(exe: S, args: &[&str]) -> io::Result<Self> {
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // SAFETY (pre_exec contract): the closure runs in the child after
        // fork and before exec; it performs only the setsid syscall and
        // error construction, with no allocation-heavy or locking work.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let (child, mut owner) = Ownership::spawn(|token| {
            let child = cmd.env(TOKEN_VAR, token).spawn()?;
            let pid = child.id().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "spawned child has no pid")
            })?;
            Ok((child, pid))
        })?;
        let pid = child.id().unwrap_or_default();
        let handle = RootHandle::Tokio(child);
        let (pgid, sid, starttime) = match verify_posture(pid) {
            Ok(values) => values,
            Err(err) => {
                let mut handle = handle;
                reap_handle_bounded(&mut handle, true, Duration::from_secs(5));
                return Err(err);
            }
        };
        owner.confirm(starttime);
        let root_pidfd = match PidFd::open(pid) {
            Ok(fd) => Some(fd),
            Err(err) => {
                let mut handle = handle;
                reap_handle_bounded(&mut handle, true, Duration::from_secs(5));
                return Err(err);
            }
        };
        let mut handle = handle;
        let tokio_io = match &mut handle {
            RootHandle::Tokio(child_ref) => TokioIo::take_from_child(child_ref),
            RootHandle::Pty(_) => unreachable!("tokio spawn path"),
        };
        Ok(Self {
            root_pid: pid,
            pgid,
            sid,
            root_starttime: starttime,
            transport: Transport::Tokio,
            state: LifecycleState::Running,
            progress: Progress::default(),
            io_timeout: Duration::from_secs(10),
            handle,
            root_pidfd,
            tokio_io: Some(tokio_io),
            pty_io: None,
            pty_master: None,
            owner,
            known_descendants: Vec::new(),
            last_report: None,
            io_end_cached: false,
            io_joined_cached: false,
        })
    }

    pub fn spawn_pty<S: AsRef<OsStr>>(
        exe: S,
        args: &[&str],
        rows: u16,
        cols: u16,
    ) -> io::Result<Self> {
        Self::spawn_pty_cwd(exe, args, rows, cols, "/")
    }

    /// POC03 adaptation: PTY spawn with an explicit child cwd
    /// (OpenCode `run` treats cwd as its project directory, so the
    /// synthetic workspace must be the cwd).
    pub fn spawn_pty_cwd<S: AsRef<OsStr>>(
        exe: S,
        args: &[&str],
        rows: u16,
        cols: u16,
        cwd: &str,
    ) -> io::Result<Self> {
        let PtyPair { master, slave } = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| never_created(format!("stage=openpty err={err:?}")))?;
        let mut builder = CommandBuilder::new(exe);
        // POC01.1 adaptation: pin the child cwd to "/" instead of
        // portable-pty's default (HOME/passwd-home lookup). For a
        // service uid without an existing home directory the default
        // makes spawn_command fail with ENOENT before exec (proven in
        // Phase 2b distinct-UID runs); "/" always exists.
        builder.cwd(cwd);
        for arg in args {
            builder.arg(arg);
        }
        let (child, mut owner) = Ownership::spawn(|token| {
            builder.env(TOKEN_VAR, token);
            let child = slave
                .spawn_command(builder)
                .map_err(|err| never_created(format!("stage=spawn_command err={err:?}")))?;
            let pid = child.process_id().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "pty child has no pid")
            })?;
            Ok((child, pid))
        })?;
        drop(slave);
        let pid = child.process_id().unwrap_or_default();
        let handle = RootHandle::Pty(child);
        let (pgid, sid, starttime) = match verify_posture(pid) {
            Ok(values) => values,
            Err(err) => {
                let mut handle = handle;
                reap_handle_bounded(&mut handle, true, Duration::from_secs(5));
                return Err(io::Error::new(
                    err.kind(),
                    format!("stage=verify_posture pid={pid}: {err}"),
                ));
            }
        };
        owner.confirm(starttime);
        let root_pidfd = match PidFd::open(pid) {
            Ok(fd) => Some(fd),
            Err(err) => {
                let mut handle = handle;
                reap_handle_bounded(&mut handle, true, Duration::from_secs(5));
                return Err(io::Error::new(
                    err.kind(),
                    format!("stage=pidfd_open pid={pid}: {err}"),
                ));
            }
        };
        let pty_io = match PtyIo::start(master.as_ref()) {
            Ok(io) => io,
            Err(err) => {
                let mut handle = handle;
                reap_handle_bounded(&mut handle, true, Duration::from_secs(5));
                return Err(io::Error::new(
                    err.kind(),
                    format!("stage=pty_io_start pid={pid}: {err}"),
                ));
            }
        };
        Ok(Self {
            root_pid: pid,
            pgid,
            sid,
            root_starttime: starttime,
            transport: Transport::Pty,
            state: LifecycleState::Running,
            progress: Progress::default(),
            io_timeout: Duration::from_secs(10),
            handle,
            root_pidfd,
            tokio_io: None,
            pty_io: Some(pty_io),
            pty_master: Some(master),
            owner,
            known_descendants: Vec::new(),
            last_report: None,
            io_end_cached: false,
            io_joined_cached: false,
        })
    }

    pub(crate) fn enter(&mut self, state: LifecycleState) {
        self.state = state;
        let step = match state {
            LifecycleState::Running => 0,
            LifecycleState::TerminatingGrace => 1,
            LifecycleState::TerminatingForce => 2,
            LifecycleState::Verifying => 3,
            LifecycleState::Terminal(_) => 4,
        };
        self.progress
            .0
            .store(step, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn progress(&self) -> Progress {
        self.progress.clone()
    }

    /// The mark every process of this execution inherits.
    pub fn token(&self) -> &str {
        self.owner.token()
    }

    /// Living processes of this execution, and orphans that might be (`containment`).
    pub fn survey(&self) -> Result<Survey, procfs::ProcError> {
        self.owner.survey()
    }

    /// Members of the root's session that belong to this execution. Only these are ever signalled.
    pub fn census(&self) -> Result<Vec<ProcInfo>, procfs::ProcError> {
        let mut members = self.survey()?.owned;
        members.retain(|p| p.session == self.sid);
        Ok(members)
    }

    /// Look at the execution's processes now and return how many of them are alive outside the
    /// root's session. Detect-only: nothing is signalled here.
    pub fn track_ancestry(&mut self) -> Result<usize, procfs::ProcError> {
        self.known_descendants = self.survey()?.owned;
        Ok(self
            .known_descendants
            .iter()
            .filter(|p| p.is_active() && p.session != self.sid)
            .count())
    }

    pub fn known_descendants(&self) -> &[ProcInfo] {
        &self.known_descendants
    }

    pub fn try_wait_direct(&mut self) -> io::Result<Option<DirectExit>> {
        self.handle.try_wait()
    }

    pub fn tokio_io_finished(&self) -> bool {
        match &self.tokio_io {
            Some(io) => io.tasks_finished(),
            None => true,
        }
    }

    pub fn stdout_text(&self) -> String {
        match (&self.tokio_io, &self.pty_io) {
            (Some(io), _) => io.stdout_text(),
            (None, Some(pty)) => pty.output.clone(),
            (None, None) => String::new(),
        }
    }

    pub fn group_exists(&self) -> io::Result<bool> {
        group_probe(self.pgid)
    }

    pub fn signal_member(&self, info: &ProcInfo, signal: i32) -> Result<(), SignalError> {
        crate::pidfd::signal_verified(info, signal)
    }

    pub fn resize_pty(&mut self, rows: u16, cols: u16) -> io::Result<()> {
        match &self.pty_master {
            Some(master) => master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("{err:?}"))),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "session has no PTY master",
            )),
        }
    }

    /// POC01.1 adaptation: drain pending PTY reader chunks into the
    /// session output buffer so `stdout_text()` is current while the
    /// session is still running (A08 only drained on finish/stop).
    pub fn drain_pty(&mut self) {
        if let Some(io) = &mut self.pty_io {
            io.drain_output();
        }
    }

    /// POC01.1 adaptation: bounded PTY stdin write for executor Input
    /// requests (A08 exposed the writer only crate-internally).
    pub fn pty_write_bounded(&self, bytes: &[u8], timeout: Duration) -> Result<(), String> {
        match &self.pty_io {
            Some(io) => io.write_bounded(bytes, timeout),
            None => Err("session has no PTY io".to_string()),
        }
    }

    pub(crate) fn tokio_io_mut(&mut self) -> Option<&mut TokioIo> {
        self.tokio_io.as_mut()
    }

    pub(crate) fn pty_io_mut(&mut self) -> Option<&mut PtyIo> {
        self.pty_io.as_mut()
    }
}
