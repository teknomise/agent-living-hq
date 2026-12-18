use crate::a09_procfs::{read_stat, ProcError, ProcInfo};
use std::fmt;
use std::io;
use std::os::unix::io::RawFd;

#[derive(Debug)]
pub struct PidFd {
    fd: RawFd,
}

impl PidFd {
    pub fn open(pid: u32) -> io::Result<Self> {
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
        // pidfd_send_signal(pidfd, sig, info, flags): four syscall
        // arguments. flags=0 uses the default scope inferred from the
        // pidfd. siginfo must carry a negative SI_* code (SI_QUEUE)
        // with sender pid/uid populated when signalling another
        // process; a zeroed si_code=0 is rejected with EPERM. In this
        // libc binding the si_pid/si_uid/si_value words live behind a
        // private union, so they are written through a local repr(C)
        // view of the first union words (kernel siginfo layout).
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        info.si_signo = signal;
        info.si_code = libc::SI_QUEUE;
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
    AlreadyGone,
    CapabilityUnavailable(io::Error),
    PermissionDenied(io::Error),
    IdentityMismatch { pid: u32 },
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
            SignalError::PermissionDenied(err) => {
                write!(f, "permission denied signalling: {err}")
            }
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
/// read identity → open pidfd → re-read identity → require
/// pid/starttime/session match → signal via pidfd.
pub fn signal_verified(expected: &ProcInfo, signal: i32) -> Result<(), SignalError> {
    let first = read_stat(expected.pid).map_err(map_proc_err)?;
    verify_identity(&first, expected)?;

    let pidfd = PidFd::open(expected.pid).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => SignalError::AlreadyGone,
        _ => SignalError::CapabilityUnavailable(err),
    })?;

    let second = read_stat(expected.pid).map_err(map_proc_err)?;
    verify_identity(&second, expected)?;

    pidfd.send_signal(signal).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => SignalError::AlreadyGone,
        io::ErrorKind::PermissionDenied => SignalError::PermissionDenied(err),
        _ => SignalError::Io(err),
    })
}

/// Supplementary liveness probe for a process group (`kill(-pgid, 0)`).
/// EPERM counts as "exists"; ESRCH as empty. Never used as signal path.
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
