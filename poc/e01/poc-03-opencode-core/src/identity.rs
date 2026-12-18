use crate::a09_pidfd::PidFd;
use crate::a09_procfs as procfs;
use std::io;
use std::os::unix::io::AsRawFd;

#[derive(Debug, Clone)]
pub struct ExpectedIdentity {
    pub principal: String,
    pub uid: u32,
    pub pid: u32,
    pub starttime: u64,
    pub cgroup: String,
}

#[derive(Debug)]
pub struct PeerIdentity {
    pub principal: String,
    pub pid: u32,
    pub uid: u32,
    pub gid: u32,
    pub starttime: u64,
    pub cgroup: String,
    pub cgroup_verified: bool,
    // Pinned peer identity for the connection lifetime; closing it on
    // disconnect never signals the peer.
    _peer_pidfd: PidFd,
}

pub fn read_expected(path: &std::path::Path) -> io::Result<ExpectedIdentity> {
    let text = std::fs::read_to_string(path)?;
    let mut principal = String::new();
    let mut uid = u32::MAX;
    let mut pid = 0u32;
    let mut starttime = 0u64;
    let mut cgroup = String::new();
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        match name.trim() {
            "principal" => principal = value.trim().to_string(),
            "uid" => uid = value.trim().parse().unwrap_or(u32::MAX),
            "pid" => pid = value.trim().parse().unwrap_or(0),
            "starttime" => starttime = value.trim().parse().unwrap_or(0),
            "cgroup" => cgroup = value.trim().to_string(),
            _ => {}
        }
    }
    if principal.is_empty() || uid == u32::MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected identity file is missing principal/uid",
        ));
    }
    Ok(ExpectedIdentity {
        principal,
        uid,
        pid,
        starttime,
        cgroup,
    })
}

fn peer_cred(fd: std::os::unix::io::RawFd) -> io::Result<(i32, u32, u32)> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((cred.pid, cred.uid, cred.gid))
}

/// Verify a connected peer against the provisioned expected identity.
/// The expected file is re-read on every connection (fresh pin after a
/// CP restart); the peer pidfd pins the process identity for the
/// connection lifetime. If the expected cgroup is empty, verification
/// fails closed unless the caller explicitly opted into the POC
/// allowance via `allow_unverified_cgroup`.
pub fn verify_peer(
    stream: &tokio::net::UnixStream,
    expected_path: &std::path::Path,
    allow_unverified_cgroup: bool,
) -> io::Result<PeerIdentity> {
    let expected = read_expected(expected_path)?;
    if expected.pid == 0 || expected.starttime == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "expected CP identity lacks a pinned pid/starttime; fail-closed",
        ));
    }
    let (pid_i32, uid, gid) = peer_cred(stream.as_raw_fd())?;
    if pid_i32 <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "peer credential has no pid",
        ));
    }
    let pid = pid_i32 as u32;
    if uid != expected.uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("peer uid {uid} != expected CP uid {}", expected.uid),
        ));
    }
    if expected.pid != 0 && pid != expected.pid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("peer pid {pid} != expected CP pid {}", expected.pid),
        ));
    }
    let info = procfs::read_stat(pid)?;
    if expected.starttime != 0 && info.starttime != expected.starttime {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "peer starttime does not match pinned identity (pid reuse or stale registration)",
        ));
    }
    let cgroup = procfs::cgroup_path_of(pid).unwrap_or_default();
    let cgroup_verified = if expected.cgroup.is_empty() {
        if allow_unverified_cgroup {
            false
        } else {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "service cgroup unverified: fail-closed (no trusted cgroup expectation)",
            ));
        }
    } else if cgroup == expected.cgroup {
        true
    } else {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "peer cgroup '{cgroup}' outside expected CP service cgroup '{}'",
                expected.cgroup
            ),
        ));
    };
    let pidfd = PidFd::open(pid)?;
    // Re-verify starttime after pinning.
    let again = procfs::read_stat(pid)?;
    if again.starttime != info.starttime {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "peer identity changed during verification",
        ));
    }
    Ok(PeerIdentity {
        principal: expected.principal.clone(),
        pid,
        uid,
        gid,
        starttime: info.starttime,
        cgroup,
        cgroup_verified,
        _peer_pidfd: pidfd,
    })
}

pub fn current_cgroup_path() -> String {
    procfs::cgroup_path_of(std::process::id()).unwrap_or_default()
}

pub fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

pub fn current_starttime() -> u64 {
    procfs::read_stat(std::process::id())
        .map(|info| info.starttime)
        .unwrap_or(0)
}
