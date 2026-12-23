use crate::procfs::{read_stat, ProcError, ProcInfo};
use std::fmt;
use std::io;
use std::os::unix::io::RawFd;

/// An owned pidfd referring to one specific process incarnation.
/// Signalling through it cannot hit a reused PID: if the original
/// process is gone the descriptor simply refers to a dead task.
pub struct PidFd {
    fd: RawFd,
}

impl PidFd {
    pub fn open(pid: u32) -> io::Result<Self> {
        // pidfd_open(pid, flags) — both integer arguments as c_ulong.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_pidfd_open,
                pid as libc::c_ulong,
                0 as libc::c_ulong,
            )
        };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self { fd: rc as RawFd })
        }
    }

    pub fn send_signal(&self, signal: i32) -> io::Result<()> {
        // pidfd_send_signal takes FOUR syscall arguments
        // (pidfd, sig, info, flags) per pidfd_send_signal(2). Omitting
        // the flags argument returned EINVAL on every signal in the
        // A07 diagnostic runs. Pass flags=0 explicitly (default scope
        // is inferred from the pidfd), plus a zeroed siginfo buffer
        // with si_signo populated.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // si_code must be a negative SI_* code when signalling another
        // process (rt_sigqueueinfo rules; pidfd_send_signal inherits
        // them): a zeroed si_code=0 is rejected with EPERM. SI_QUEUE
        // with sender pid/uid populated follows the man-page example.
        info.si_signo = signal;
        info.si_code = libc::SI_QUEUE;
        // The libc binding keeps `_sifields` private and exposes
        // si_pid/si_uid/si_value only as read accessors, and it does not
        // export kill_siginfo/rt_siginfo types. The kernel layout of
        // siginfo_t after si_errno is fixed: si_code buffer, then the
        // union whose first words are {si_pid: pid_t, si_uid: uid_t},
        // with si_value.sival_int overlapping the same storage.
        // Write those words through a local repr(C) view.
        #[repr(C)]
        struct SiginfoBody {
            si_pid: libc::pid_t,
            si_uid: libc::uid_t,
            si_value_int: libc::c_int,
        }
        unsafe {
            let base = &mut info as *mut libc::siginfo_t as *mut u8;
            let body = base
                .add(std::mem::offset_of!(libc::siginfo_t, si_code) + std::mem::size_of::<i32>())
                as *mut SiginfoBody;
            (*body).si_pid = libc::getpid();
            (*body).si_uid = libc::getuid();
            (*body).si_value_int = 0;
        }
        let rc = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.fd as libc::c_ulong,
                signal as libc::c_ulong,
                &mut info as *mut libc::siginfo_t,
                0 as libc::c_ulong,
            )
        };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn raw_fd(&self) -> RawFd {
        self.fd
    }
}

impl Drop for PidFd {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe {
                libc::close(self.fd);
            }
        }
    }
}

#[derive(Debug)]
pub enum SignalError {
    /// The process is gone at some point during the verified procedure.
    AlreadyGone,
    /// pidfd_open/send is unavailable, rejected (seccomp/EPERM at open),
    /// or otherwise unusable. Callers must fail closed on this variant:
    /// never fall back to signalling a bare numeric PID.
    CapabilityUnavailable(io::Error),
    PermissionDenied(io::Error),
    IdentityMismatch {
        pid: u32,
    },
    Proc(ProcError),
    Io(io::Error),
}

impl fmt::Display for SignalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignalError::AlreadyGone => write!(f, "process already gone"),
            SignalError::CapabilityUnavailable(err) => {
                write!(f, "pidfd capability unavailable: {err}")
            }
            SignalError::PermissionDenied(err) => write!(f, "permission denied signalling: {err}"),
            SignalError::IdentityMismatch { pid } => {
                write!(
                    f,
                    "identity mismatch for pid {pid} (starttime/session changed)"
                )
            }
            SignalError::Proc(err) => write!(f, "procfs error: {err}"),
            SignalError::Io(err) => write!(f, "io error signalling: {err}"),
        }
    }
}

impl std::error::Error for SignalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SignalError::CapabilityUnavailable(err)
            | SignalError::PermissionDenied(err)
            | SignalError::Io(err) => Some(err),
            SignalError::Proc(err) => Some(err),
            _ => None,
        }
    }
}

fn verify_identity(actual: &ProcInfo, expected: &ProcInfo) -> Result<(), SignalError> {
    if actual.pid != expected.pid
        || actual.starttime != expected.starttime
        || actual.session != expected.session
    {
        return Err(SignalError::IdentityMismatch { pid: expected.pid });
    }
    Ok(())
}

fn map_proc_err(err: ProcError) -> SignalError {
    match err {
        ProcError::NotFound(_) => SignalError::AlreadyGone,
        ProcError::Permission(_, source) => SignalError::PermissionDenied(source),
        other => SignalError::Proc(other),
    }
}

/// The mandatory verified-signal procedure for one process:
/// read identity from /proc → open pidfd → re-read identity →
/// require pid/starttime/session still match → signal via pidfd.
pub fn signal_verified(expected: &ProcInfo, signal: i32) -> Result<(), SignalError> {
    let first = read_stat(expected.pid).map_err(map_proc_err)?;
    verify_identity(&first, expected)?;

    let pidfd = PidFd::open(expected.pid).map_err(|err| match err.kind() {
        _ if err.raw_os_error() == Some(libc::ESRCH) => SignalError::AlreadyGone,
        io::ErrorKind::NotFound => SignalError::AlreadyGone,
        _ => SignalError::CapabilityUnavailable(err),
    })?;

    let second = read_stat(expected.pid).map_err(map_proc_err)?;
    verify_identity(&second, expected)?;

    pidfd.send_signal(signal).map_err(|err| match err.kind() {
        _ if err.raw_os_error() == Some(libc::ESRCH) => SignalError::AlreadyGone,
        io::ErrorKind::NotFound => SignalError::AlreadyGone,
        io::ErrorKind::PermissionDenied => SignalError::PermissionDenied(err),
        _ => SignalError::Io(err),
    })
}

/// Liveness probe for a process group: `kill(-pgid, 0)`.
/// Returns Ok(true) when the group exists (EPERM also counts as exists),
/// Ok(false) on ESRCH (group empty), and retries briefly on EINTR.
pub fn group_probe(pgid: i32) -> io::Result<bool> {
    if pgid <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pgid must be positive for a group probe",
        ));
    }
    loop {
        let rc = unsafe { libc::kill(-pgid, 0) };
        if rc == 0 {
            return Ok(true);
        }
        let err = io::Error::last_os_error();
        match err.kind() {
            io::ErrorKind::NotFound => return Ok(false),
            io::ErrorKind::PermissionDenied => return Ok(true),
            io::ErrorKind::Interrupted => continue,
            _ => return Err(err),
        }
    }
}
