use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcInfo {
    pub pid: u32,
    pub state: char,
    pub ppid: u32,
    pub pgrp: i32,
    pub session: i32,
    pub starttime: u64,
}

impl ProcInfo {
    pub fn is_zombie(&self) -> bool {
        self.state == 'Z'
    }
    /// Active means not zombie and not dead (X/x). Zombies are recorded
    /// separately: they are no longer executing, but they are not yet
    /// reaped either.
    pub fn is_active(&self) -> bool {
        self.state != 'Z' && self.state != 'X' && self.state != 'x'
    }
}

#[derive(Debug)]
pub enum ProcError {
    NotFound(u32),
    Permission(u32, std::io::Error),
    Parse { pid: u32, message: String },
    Io { pid: u32, source: std::io::Error },
}

impl fmt::Display for ProcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProcError::NotFound(pid) => write!(f, "process {pid} not found"),
            ProcError::Permission(pid, err) => {
                write!(f, "permission denied reading process {pid}: {err}")
            }
            ProcError::Parse { pid, message } => {
                write!(f, "parse error for process {pid}: {message}")
            }
            ProcError::Io { pid, source } => write!(f, "io error reading process {pid}: {source}"),
        }
    }
}

impl std::error::Error for ProcError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ProcError::Permission(_, err) => Some(err),
            ProcError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<ProcError> for std::io::Error {
    fn from(err: ProcError) -> Self {
        let kind = match &err {
            ProcError::NotFound(_) => std::io::ErrorKind::NotFound,
            ProcError::Permission(_, _) => std::io::ErrorKind::PermissionDenied,
            ProcError::Parse { .. } => std::io::ErrorKind::InvalidData,
            ProcError::Io { source, .. } => source.kind(),
        };
        std::io::Error::new(kind, err)
    }
}

/// Parse one `/proc/<pid>/stat` line. `comm` (field 2, in parentheses)
/// may contain spaces and parentheses, so fields after it are taken
/// from the *last* `)` in the line, never by splitting the whole line.
pub fn parse_stat_content(pid: u32, content: &str) -> Result<ProcInfo, ProcError> {
    let parse_err = |message: &str| ProcError::Parse {
        pid,
        message: message.to_string(),
    };
    let open = content
        .find('(')
        .ok_or_else(|| parse_err("missing '(' before comm"))?;
    let close = content
        .rfind(')')
        .ok_or_else(|| parse_err("missing ')' after comm"))?;
    let head_pid: u32 = content[..open]
        .trim()
        .parse()
        .map_err(|_| parse_err("pid field is not a number"))?;
    if head_pid != pid {
        return Err(parse_err("pid field does not match requested pid"));
    }
    let rest: Vec<&str> = content[close + 1..].split_whitespace().collect();
    // rest[0] is field 3 (state); field 22 (starttime) is rest[19].
    if rest.len() < 20 {
        return Err(parse_err("stat line has fewer than 22 fields"));
    }
    let state = rest[0]
        .chars()
        .next()
        .ok_or_else(|| parse_err("empty state"))?;
    let parse_u32 = |idx: usize, what: &str| -> Result<u32, ProcError> {
        rest[idx]
            .parse()
            .map_err(|_| parse_err(&format!("{what} field is not a number")))
    };
    let parse_i32 = |idx: usize, what: &str| -> Result<i32, ProcError> {
        rest[idx]
            .parse()
            .map_err(|_| parse_err(&format!("{what} field is not a number")))
    };
    Ok(ProcInfo {
        pid,
        state,
        ppid: parse_u32(1, "ppid")?,
        pgrp: parse_i32(2, "pgrp")?,
        session: parse_i32(3, "session")?,
        starttime: rest[19]
            .parse()
            .map_err(|_| parse_err("starttime field is not a number"))?,
    })
}

pub fn read_stat(pid: u32) -> Result<ProcInfo, ProcError> {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(content) => parse_stat_content(pid, &content),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(ProcError::NotFound(pid)),
        // It ended between the open and the read.
        Err(err) if err.raw_os_error() == Some(libc::ESRCH) => Err(ProcError::NotFound(pid)),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(ProcError::Permission(pid, err))
        }
        Err(source) => Err(ProcError::Io { pid, source }),
    }
}

/// Census helper: read one stat, mapping disappearance to `None` is the
/// caller's choice; this function propagates a typed error.
pub fn read_stat_optional(pid: u32) -> Result<Option<ProcInfo>, ProcError> {
    match read_stat(pid) {
        Ok(info) => Ok(Some(info)),
        Err(ProcError::NotFound(_)) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Every process currently visible in `/proc` (one pass). Processes that vanish between the
/// directory listing and the stat read are skipped; any other error aborts, so a caller never
/// treats an unreadable table as an empty one.
pub fn all_processes() -> Result<Vec<ProcInfo>, ProcError> {
    let entries = std::fs::read_dir("/proc").map_err(|source| ProcError::Io { pid: 0, source })?;
    let mut all = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ProcError::Io { pid: 0, source })?;
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        match read_stat(pid) {
            Ok(info) => all.push(info),
            Err(ProcError::NotFound(_)) => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(all)
}

/// Enumerate every process whose session id equals `sid`.
///
/// Processes that vanish between the directory listing and the stat read
/// are skipped (documented race; the next census confirms absence). Any
/// other error — permission, parse, or IO — aborts the census with that
/// typed error, because silently skipping an unreadable entry could hide
/// a live session member.
pub fn census_by_sid(sid: i32) -> Result<Vec<ProcInfo>, ProcError> {
    let entries = std::fs::read_dir("/proc").map_err(|source| ProcError::Io { pid: 0, source })?;
    let mut members = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ProcError::Io { pid: 0, source })?;
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        match read_stat(pid) {
            Ok(info) => {
                if info.session == sid {
                    members.push(info);
                }
            }
            Err(ProcError::NotFound(_)) => continue,
            Err(err) => return Err(err),
        }
    }
    members.sort_by_key(|info| info.pid);
    Ok(members)
}
