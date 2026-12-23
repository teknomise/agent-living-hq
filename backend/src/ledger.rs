use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Deterministic payload fingerprint (FNV-1a over the canonical JSON
/// encoding). Equality of canonical payloads is the dedupe test; the
/// hash is stored with the key in the claiming transaction.
pub fn payload_hash(canonical_payload: &str) -> String {
    fnv1a_hex(canonical_payload.as_bytes())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordState {
    Prepared,
    DispatchAttempted,
    ExecPermitted,
    Executing,
    Completed,
    Unknown,
    Tombstone,
    Purged,
}

impl RecordState {
    pub fn as_str(&self) -> &'static str {
        match self {
            RecordState::Prepared => "PREPARED",
            RecordState::DispatchAttempted => "DISPATCH_ATTEMPTED",
            RecordState::ExecPermitted => "EXEC_PERMITTED",
            RecordState::Executing => "EXECUTING",
            RecordState::Completed => "COMPLETED",
            RecordState::Unknown => "UNKNOWN",
            RecordState::Tombstone => "TOMBSTONE",
            RecordState::Purged => "PURGED",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "PREPARED" => RecordState::Prepared,
            "DISPATCH_ATTEMPTED" => RecordState::DispatchAttempted,
            "EXEC_PERMITTED" => RecordState::ExecPermitted,
            "EXECUTING" => RecordState::Executing,
            "COMPLETED" => RecordState::Completed,
            "UNKNOWN" => RecordState::Unknown,
            "TOMBSTONE" => RecordState::Tombstone,
            "PURGED" => RecordState::Purged,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct LedgerRecord {
    pub principal: String,
    pub key: String,
    pub payload_hash: String,
    pub state: RecordState,
    pub session_id: Option<String>,
    pub generation: u64,
    pub pid: Option<u32>,
    pub starttime: Option<u64>,
    pub sid: Option<i32>,
    pub pgid: Option<i32>,
    pub anchor: Option<String>,
    pub anchor_id: Option<String>,
    pub outcome: Option<String>,
    /// R2B F2: Executor instance (boot) that spawned the process. `None` = recorded before
    /// instances existed, or never spawned: unknown, never guessed.
    pub executor_instance_id: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug)]
pub enum ClaimOutcome {
    New(LedgerRecord),
    Existing(LedgerRecord),
    Conflict,
}

#[derive(Debug)]
pub enum DispatchOutcome {
    Won(LedgerRecord),
    Already(LedgerRecord),
    Conflict,
}

/// Append-only JSON-lines ledger with per-record FNV checksum.
/// Each append is flushed and fsynced before the in-memory state is
/// mutated; directory fsync happens at creation. A torn final fragment
/// (no trailing newline) is truncated on open; corruption anywhere
/// else fails closed.
pub struct Ledger {
    path: PathBuf,
    epoch: u64,
    pub rollback_detected: bool,
    records: HashMap<(String, String), LedgerRecord>,
    retention_ms: u64,
    tombstone_ms: u64,
    // Held for the whole Executor lifetime. std File opens are
    // O_CLOEXEC on Unix, so spawned workloads never inherit this fd
    // (and with it a share of the lock). The kernel releases the lock
    // automatically when the holding process exits.
    _lock_file: File,
    // Pinned ancestry of the lock directory: (path, dev, inode, uid)
    // per component from "/" down to the lock parent, captured at
    // acquisition and re-verifiable for the whole lifetime.
    lock_ancestry: Vec<(PathBuf, u64, u64, u32)>,
    lock_dev: u64,
    lock_ino: u64,
}

fn signed_line(mut obj: Map<String, Value>) -> String {
    obj.remove("checksum");
    let canonical = serde_json::to_string(&Value::Object(obj.clone())).unwrap_or_default();
    obj.insert(
        "checksum".to_string(),
        Value::String(fnv1a_hex(canonical.as_bytes())),
    );
    serde_json::to_string(&Value::Object(obj)).unwrap_or_default()
}

fn verify_line(line: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(line).map_err(|err| format!("invalid json: {err}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "record is not an object".to_string())?;
    let checksum = obj
        .get("checksum")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing checksum".to_string())?;
    let mut unsigned = obj.clone();
    unsigned.remove("checksum");
    let canonical =
        serde_json::to_string(&Value::Object(unsigned)).map_err(|err| format!("encode: {err}"))?;
    if fnv1a_hex(canonical.as_bytes()) != checksum {
        return Err("checksum mismatch".to_string());
    }
    Ok(value)
}

/// Capture the pinned identity chain of every directory component on
/// the lock file's path: (path, dev, inode, uid) from "/" down to the
/// lock parent. Any symlinked component is refused. A component that
/// is group/world-writable is refused unless it is a root-owned sticky
/// directory (e.g. /tmp), where the sticky bit prevents non-owners from
/// replacing entries despite world-writability.
pub fn capture_lock_ancestry(parent: &Path) -> Result<Vec<(PathBuf, u64, u64, u32)>, String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let absolute = if parent.is_absolute() {
        parent.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| format!("resolve lock parent: {err}"))?
            .join(parent)
    };
    let mut ancestry: Vec<(PathBuf, u64, u64, u32)> = Vec::new();
    let mut current = PathBuf::from("/");
    {
        let meta = std::fs::symlink_metadata(&current)
            .map_err(|err| format!("stat lock ancestor {}: {err}", current.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("lock ancestor / is not a real directory".to_string());
        }
        ancestry.push((current.clone(), meta.dev(), meta.ino(), meta.uid()));
    }
    for component in absolute.components() {
        use std::path::Component;
        match component {
            Component::RootDir | Component::CurDir => continue,
            Component::ParentDir => {
                return Err(
                    "ledger lock path contains '..'; refusing ambiguous ancestry".to_string(),
                )
            }
            Component::Normal(part) => current.push(part),
            Component::Prefix(_) => continue,
        }
        let meta = std::fs::symlink_metadata(&current)
            .map_err(|err| format!("stat lock ancestor {}: {err}", current.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "ledger lock ancestor {} is a symlink; refusing redirected lock path",
                current.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "ledger lock ancestor {} is not a directory",
                current.display()
            ));
        }
        let mode = meta.permissions().mode();
        let sticky_root_exception = mode & 0o1000 != 0 && meta.uid() == 0;
        if mode & 0o022 != 0 && !sticky_root_exception {
            return Err(format!(
                "ledger lock ancestor {} is group/world-writable without root sticky protection (mode {:o})",
                current.display(),
                mode & 0o7777
            ));
        }
        ancestry.push((current.clone(), meta.dev(), meta.ino(), meta.uid()));
    }
    Ok(ancestry)
}

pub fn verify_lock_ancestry_against(expected: &[(PathBuf, u64, u64, u32)]) -> Result<(), String> {
    let Some((parent, _, _, _)) = expected.last() else {
        return Ok(());
    };
    let now = capture_lock_ancestry(parent)?;
    if now != expected {
        return Err(format!(
            "ledger lock ancestry changed since acquisition (expected {:?}, found {:?})",
            expected
                .iter()
                .map(|(p, d, i, _)| (p.display().to_string(), *d, *i))
                .collect::<Vec<_>>(),
            now.iter()
                .map(|(p, d, i, _)| (p.display().to_string(), *d, *i))
                .collect::<Vec<_>>()
        ));
    }
    Ok(())
}

/// Acquire the cross-process single-writer lock for a ledger file.
/// Non-blocking: a second Executor fails fast instead of waiting or,
/// worse, proceeding unlocked. The returned File must be kept alive
/// for the Executor's whole lifetime.
///
/// Integrity hardening (any failure is fatal, no fallback):
/// - the lock *directory* must exist as a real directory owned by the
///   Executor euid and not be group/world-writable (an attacker who can
///   write there could unlink/replace the lock file);
/// - the lock file must be a regular file, never a symlink — opened
///   with O_NOFOLLOW so a symlink planted at the path (or swapped in
///   during the open) is refused with ELOOP rather than followed;
/// - after open, the file's (dev, inode, owner) are verified against
///   the pre-open `lstat`: an inode replacement between check and open
///   is detected and refused;
/// - new lock files are created mode 0600.
pub fn acquire_single_writer_lock(
    ledger_path: &Path,
) -> Result<(File, Vec<(PathBuf, u64, u64, u32)>, u64, u64), String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;

    fn io_err(context: &str, err: std::io::Error) -> String {
        format!("{context}: {err}")
    }

    let mut lock_path = ledger_path.to_path_buf();
    lock_path.set_extension("lock");
    let euid = unsafe { libc::geteuid() };

    if let Some(parent) = lock_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| io_err("create ledger lock dir", err))?;
            let dir_meta = std::fs::symlink_metadata(parent)
                .map_err(|err| io_err("stat ledger lock dir", err))?;
            if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
                return Err(format!(
                    "ledger lock directory {} is not a real directory",
                    parent.display()
                ));
            }
            if dir_meta.uid() != euid {
                return Err(format!(
                    "ledger lock directory {} is not owned by the Executor uid",
                    parent.display()
                ));
            }
            if dir_meta.permissions().mode() & 0o022 != 0 {
                return Err(format!(
                    "ledger lock directory {} is group/world-writable; lock file could be replaced",
                    parent.display()
                ));
            }
        }
    }

    // Pin the whole ancestry chain before touching the lock file: a
    // symlinked or world-writable ancestor would redirect or expose
    // the lock regardless of the immediate parent's checks above.
    let lock_ancestry: Vec<(PathBuf, u64, u64, u32)> = match lock_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => capture_lock_ancestry(parent)?,
        _ => Vec::new(),
    };

    // Pre-open identity capture (if the file already exists).
    let pre_existing: Option<(u64, u64)> = match std::fs::symlink_metadata(&lock_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "ledger lock path {} is a symlink; refusing to follow it",
                    lock_path.display()
                ));
            }
            if !meta.is_file() {
                return Err(format!(
                    "ledger lock path {} is not a regular file",
                    lock_path.display()
                ));
            }
            if meta.uid() != euid {
                return Err(format!(
                    "ledger lock file {} is not owned by the Executor uid",
                    lock_path.display()
                ));
            }
            if meta.permissions().mode() & 0o022 != 0 {
                return Err(format!(
                    "ledger lock file {} is group/world-writable",
                    lock_path.display()
                ));
            }
            Some((meta.dev(), meta.ino()))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io_err("stat ledger lock file", err)),
    };

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
        .map_err(|err| {
            io_err(
                &format!("open ledger lock file {}", lock_path.display()),
                err,
            )
        })?;

    // Post-open verification against the pre-open identity.
    let opened_meta = file
        .metadata()
        .map_err(|err| io_err("stat opened ledger lock file", err))?;
    if !opened_meta.is_file() || opened_meta.uid() != euid {
        return Err("opened ledger lock file failed owner/type verification".to_string());
    }
    if let Some((dev, ino)) = pre_existing {
        if opened_meta.dev() != dev || opened_meta.ino() != ino {
            return Err(format!(
                "ledger lock file {} inode changed during open (replacement detected)",
                lock_path.display()
            ));
        }
    }

    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::WouldBlock {
            return Err(format!(
                "ledger already locked by another Executor (lock file {}): single-writer guarantee",
                lock_path.display()
            ));
        }
        return Err(format!(
            "failed to flock ledger lock {}: {err}",
            lock_path.display()
        ));
    }

    // Post-lock re-verification: the ancestry chain and the lock inode
    // must still be exactly the objects pinned before the flock. Any
    // substitution during acquisition fails closed (dropping `file`
    // releases the just-taken flock).
    verify_lock_ancestry_against(&lock_ancestry)?;
    let opened_now = file
        .metadata()
        .map_err(|err| io_err("stat locked ledger lock file", err))?;
    if opened_now.dev() != opened_meta.dev() || opened_now.ino() != opened_meta.ino() {
        return Err(
            "ledger lock inode changed during acquisition (replacement detected)".to_string(),
        );
    }
    Ok((file, lock_ancestry, opened_meta.dev(), opened_meta.ino()))
}

fn read_epoch_file(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
}

fn write_epoch_file(path: &Path, epoch: u64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
    {
        let _ = writeln!(file, "{epoch}");
        let _ = file.sync_all();
    }
}

fn fsync_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
}

impl Ledger {
    pub fn open(
        path: &Path,
        external_epoch_path: &Path,
        retention_ms: u64,
        tombstone_ms: u64,
    ) -> Result<Self, String> {
        // Single-writer guarantee across processes: take an exclusive,
        // non-blocking flock on `<ledger>.lock` BEFORE reading or
        // writing any ledger state. A second Executor on the same
        // ledger fails startup here; there is no fallback path.
        let (lock_file, lock_ancestry, lock_dev, lock_ino) = acquire_single_writer_lock(path)?;
        let external_epoch = read_epoch_file(external_epoch_path);
        let mut epoch: u64;
        let mut rollback_detected = false;
        let mut records: HashMap<(String, String), LedgerRecord> = HashMap::new();

        if path.exists() {
            let mut content = String::new();
            File::open(path)
                .map_err(|err| format!("open ledger: {err}"))?
                .read_to_string(&mut content)
                .map_err(|err| format!("read ledger: {err}"))?;
            let ends_with_newline = content.ends_with('\n') || content.is_empty();
            let mut good_bytes: usize = 0;
            let mut header_epoch: Option<u64> = None;
            let lines: Vec<&str> = content.split_inclusive('\n').collect();
            for (index, raw_line) in lines.iter().enumerate() {
                let is_last = index + 1 == lines.len();
                let line = raw_line.trim_end_matches(['\n', '\r']);
                if line.is_empty() {
                    good_bytes += raw_line.len();
                    continue;
                }
                match verify_line(line) {
                    Ok(value) => {
                        if index == 0 {
                            header_epoch = value.get("epoch").and_then(|v| v.as_u64());
                        } else {
                            Self::apply(&mut records, &value);
                        }
                        good_bytes += raw_line.len();
                    }
                    Err(message) => {
                        if is_last && !ends_with_newline {
                            // Torn final record: truncate to last good offset.
                            let file = OpenOptions::new()
                                .write(true)
                                .open(path)
                                .map_err(|err| format!("open torn ledger: {err}"))?;
                            file.set_len(good_bytes as u64)
                                .map_err(|err| format!("truncate torn ledger: {err}"))?;
                            file.sync_all()
                                .map_err(|err| format!("sync truncated ledger: {err}"))?;
                            break;
                        }
                        return Err(format!(
                            "corrupt ledger record at line {}: {message}",
                            index + 1
                        ));
                    }
                }
            }
            epoch = header_epoch.unwrap_or(1);
            match external_epoch {
                None => write_epoch_file(external_epoch_path, epoch),
                Some(ext) if ext > epoch => {
                    rollback_detected = true;
                    epoch = ext;
                }
                _ => {}
            }
        } else {
            epoch = external_epoch.unwrap_or(1);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| format!("create ledger dir: {err}"))?;
            }
            let header = signed_line({
                let mut obj = Map::new();
                obj.insert("kind".into(), Value::String("header".into()));
                obj.insert("epoch".into(), json!(epoch));
                obj
            });
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|err| format!("create ledger: {err}"))?;
            file.write_all(format!("{header}\n").as_bytes())
                .map_err(|err| format!("write ledger header: {err}"))?;
            file.sync_all()
                .map_err(|err| format!("sync ledger header: {err}"))?;
            fsync_dir(path);
            if read_epoch_file(external_epoch_path).is_none() {
                write_epoch_file(external_epoch_path, epoch);
            }
        }

        Ok(Self {
            path: path.to_path_buf(),
            epoch,
            rollback_detected,
            records,
            retention_ms,
            tombstone_ms,
            _lock_file: lock_file,
            lock_ancestry,
            lock_dev,
            lock_ino,
        })
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Re-verify, at any later moment, that the lock directory ancestry
    /// and the lock file inode are still the pinned objects acquired at
    /// startup. A replaced parent directory or lock file fails here
    /// even though the flock itself is still held on the old inode.
    pub fn verify_lock_ancestry(&self) -> Result<(), String> {
        use std::os::unix::fs::MetadataExt;
        verify_lock_ancestry_against(&self.lock_ancestry)?;
        let mut lock_path = self.path.clone();
        lock_path.set_extension("lock");
        let meta = std::fs::symlink_metadata(&lock_path)
            .map_err(|err| format!("stat ledger lock file: {err}"))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("ledger lock path is no longer a regular file".to_string());
        }
        if meta.dev() != self.lock_dev || meta.ino() != self.lock_ino {
            return Err(
                "ledger lock inode changed since acquisition (replacement detected)".to_string(),
            );
        }
        Ok(())
    }

    fn apply(records: &mut HashMap<(String, String), LedgerRecord>, value: &Value) {
        let get_str = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or("");
        let principal = get_str("principal").to_string();
        let key = get_str("key").to_string();
        if principal.is_empty() || key.is_empty() {
            return;
        }
        let map_key = (principal.clone(), key.clone());
        match get_str("kind") {
            "prepared" => {
                records.insert(
                    map_key,
                    LedgerRecord {
                        principal,
                        key,
                        payload_hash: get_str("payload_hash").to_string(),
                        state: RecordState::Prepared,
                        session_id: None,
                        generation: 0,
                        pid: None,
                        starttime: None,
                        sid: None,
                        pgid: None,
                        anchor: None,
                        anchor_id: None,
                        outcome: None,
                        executor_instance_id: None,
                        created_ms: value.get("ts_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                        updated_ms: value.get("ts_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                    },
                );
            }
            "dispatch_attempted" => {
                if let Some(record) = records.get_mut(&map_key) {
                    record.state = RecordState::DispatchAttempted;
                    record.anchor = value
                        .get("anchor")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.anchor_id = value
                        .get("anchor_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.updated_ms = value
                        .get("ts_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(record.updated_ms);
                }
            }
            "exec_permitted" => {
                if let Some(record) = records.get_mut(&map_key) {
                    record.state = RecordState::ExecPermitted;
                    record.updated_ms = value
                        .get("ts_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(record.updated_ms);
                }
            }
            "executing" => {
                if let Some(record) = records.get_mut(&map_key) {
                    record.state = RecordState::Executing;
                    record.session_id = value
                        .get("session_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.generation = value
                        .get("generation")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    record.executor_instance_id = value
                        .get("executor_instance_id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    record.pid = value.get("pid").and_then(|v| v.as_u64()).map(|n| n as u32);
                    record.starttime = value.get("starttime").and_then(|v| v.as_u64());
                    record.sid = value.get("sid").and_then(|v| v.as_i64()).map(|n| n as i32);
                    record.pgid = value.get("pgid").and_then(|v| v.as_i64()).map(|n| n as i32);
                    record.anchor = value
                        .get("anchor")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.anchor_id = value
                        .get("anchor_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.updated_ms = value
                        .get("ts_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(record.updated_ms);
                }
            }
            "completed" | "unknown" => {
                if let Some(record) = records.get_mut(&map_key) {
                    record.state = if get_str("kind") == "completed" {
                        RecordState::Completed
                    } else {
                        RecordState::Unknown
                    };
                    record.outcome = value
                        .get("outcome")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    record.updated_ms = value
                        .get("ts_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(record.updated_ms);
                }
            }
            "tombstone" => {
                if let Some(record) = records.get_mut(&map_key) {
                    record.state = RecordState::Tombstone;
                    record.updated_ms = value
                        .get("ts_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(record.updated_ms);
                }
            }
            "purged" => {
                records.remove(&map_key);
            }
            _ => {}
        }
    }

    fn append(&mut self, mut obj: Map<String, Value>) -> Result<(), String> {
        obj.insert("epoch".to_string(), json!(self.epoch));
        obj.insert("ts_ms".to_string(), json!(now_ms()));
        let line = signed_line(obj);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|err| format!("open ledger append: {err}"))?;
        file.write_all(format!("{line}\n").as_bytes())
            .map_err(|err| format!("write ledger record: {err}"))?;
        file.flush()
            .map_err(|err| format!("flush ledger record: {err}"))?;
        file.sync_all()
            .map_err(|err| format!("sync ledger record: {err}"))?;
        Ok(())
    }

    fn event(
        kind: &str,
        principal: &str,
        key: &str,
        extra: Vec<(&str, Value)>,
    ) -> Map<String, Value> {
        let mut obj = Map::new();
        obj.insert("kind".to_string(), Value::String(kind.to_string()));
        obj.insert(
            "principal".to_string(),
            Value::String(principal.to_string()),
        );
        obj.insert("key".to_string(), Value::String(key.to_string()));
        for (field, value) in extra {
            obj.insert(field.to_string(), value);
        }
        obj
    }

    /// Claim `(principal, key)`. Same payload returns the existing
    /// record; a different payload hash is a conflict. Caller must
    /// hold no other ledger lock (method takes &mut self — callers
    /// serialize through the Executor-side Mutex, which is the
    /// single-writer serialization point for the claim).
    pub fn prepare(
        &mut self,
        principal: &str,
        key: &str,
        hash: &str,
    ) -> Result<ClaimOutcome, String> {
        self.prune_expired();
        let map_key = (principal.to_string(), key.to_string());
        if let Some(existing) = self.records.get(&map_key) {
            if existing.payload_hash != hash {
                return Ok(ClaimOutcome::Conflict);
            }
            return Ok(ClaimOutcome::Existing(existing.clone()));
        }
        let now = now_ms();
        self.append(Self::event(
            "prepared",
            principal,
            key,
            vec![("payload_hash", Value::String(hash.to_string()))],
        ))?;
        let record = LedgerRecord {
            principal: principal.to_string(),
            key: key.to_string(),
            payload_hash: hash.to_string(),
            state: RecordState::Prepared,
            session_id: None,
            generation: 0,
            pid: None,
            starttime: None,
            sid: None,
            pgid: None,
            anchor: None,
            anchor_id: None,
            outcome: None,
            executor_instance_id: None,
            created_ms: now,
            updated_ms: now,
        };
        self.records.insert(map_key, record.clone());
        Ok(ClaimOutcome::New(record))
    }

    /// Conditional PREPARED -> DISPATCH_ATTEMPTED transition. Exactly
    /// one caller wins; the transition is appended and fsynced before
    /// this returns (callers must spawn only after Ok(Won)).
    pub fn mark_dispatch_attempted(
        &mut self,
        principal: &str,
        key: &str,
        anchor: Option<&str>,
        anchor_id: Option<&str>,
    ) -> Result<DispatchOutcome, String> {
        let map_key = (principal.to_string(), key.to_string());
        let Some(record) = self.records.get(&map_key).cloned() else {
            return Err("dispatch attempted for unknown key".to_string());
        };
        if record.state != RecordState::Prepared {
            return Ok(DispatchOutcome::Already(record));
        }
        self.append(Self::event(
            "dispatch_attempted",
            principal,
            key,
            vec![
                (
                    "anchor",
                    anchor
                        .map(|a| Value::String(a.to_string()))
                        .unwrap_or(Value::Null),
                ),
                (
                    "anchor_id",
                    anchor_id
                        .map(|a| Value::String(a.to_string()))
                        .unwrap_or(Value::Null),
                ),
            ],
        ))?;
        let updated = {
            let entry = self.records.get_mut(&map_key).expect("record exists");
            entry.state = RecordState::DispatchAttempted;
            entry.anchor = anchor.map(|a| a.to_string());
            entry.anchor_id = anchor_id.map(|a| a.to_string());
            entry.updated_ms = now_ms();
            entry.clone()
        };
        Ok(DispatchOutcome::Won(updated))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_executing(
        &mut self,
        principal: &str,
        key: &str,
        session_id: &str,
        generation: u64,
        executor_instance_id: &str,
        pid: u32,
        starttime: u64,
        sid: i32,
        pgid: i32,
        anchor: Option<&str>,
        anchor_id: Option<&str>,
    ) -> Result<LedgerRecord, String> {
        self.append(Self::event(
            "executing",
            principal,
            key,
            vec![
                ("session_id", Value::String(session_id.to_string())),
                ("generation", json!(generation)),
                ("executor_instance_id", json!(executor_instance_id)),
                ("pid", json!(pid)),
                ("starttime", json!(starttime)),
                ("sid", json!(sid)),
                ("pgid", json!(pgid)),
                (
                    "anchor",
                    anchor
                        .map(|a| Value::String(a.to_string()))
                        .unwrap_or(Value::Null),
                ),
                (
                    "anchor_id",
                    anchor_id
                        .map(|a| Value::String(a.to_string()))
                        .unwrap_or(Value::Null),
                ),
            ],
        ))?;
        let map_key = (principal.to_string(), key.to_string());
        let entry = self
            .records
            .get_mut(&map_key)
            .ok_or_else(|| "executing for unknown key".to_string())?;
        entry.state = RecordState::Executing;
        entry.session_id = Some(session_id.to_string());
        entry.generation = generation;
        entry.executor_instance_id =
            Some(executor_instance_id.to_string()).filter(|s| !s.is_empty());
        entry.pid = Some(pid);
        entry.starttime = Some(starttime);
        entry.sid = Some(sid);
        entry.pgid = Some(pgid);
        entry.anchor = anchor.map(|a| a.to_string());
        entry.anchor_id = anchor_id.map(|a| a.to_string());
        entry.updated_ms = now_ms();
        Ok(entry.clone())
    }

    /// Durable EXEC_PERMITTED transition: recorded before the go-file
    /// that permits the launcher to exec the workload. Recovery can
    /// thereby distinguish "permission not yet granted" from "granted"
    /// — but permission granted still does not prove exec happened.
    pub fn record_exec_permitted(
        &mut self,
        principal: &str,
        key: &str,
    ) -> Result<LedgerRecord, String> {
        self.append(Self::event("exec_permitted", principal, key, vec![]))?;
        let map_key = (principal.to_string(), key.to_string());
        let entry = self
            .records
            .get_mut(&map_key)
            .ok_or_else(|| "exec_permitted for unknown key".to_string())?;
        entry.state = RecordState::ExecPermitted;
        entry.updated_ms = now_ms();
        Ok(entry.clone())
    }

    pub fn record_terminal(
        &mut self,
        principal: &str,
        key: &str,
        completed: bool,
        outcome: &str,
    ) -> Result<LedgerRecord, String> {
        self.append(Self::event(
            if completed { "completed" } else { "unknown" },
            principal,
            key,
            vec![("outcome", Value::String(outcome.to_string()))],
        ))?;
        let map_key = (principal.to_string(), key.to_string());
        let entry = self
            .records
            .get_mut(&map_key)
            .ok_or_else(|| "terminal for unknown key".to_string())?;
        entry.state = if completed {
            RecordState::Completed
        } else {
            RecordState::Unknown
        };
        entry.outcome = Some(outcome.to_string());
        entry.updated_ms = now_ms();
        Ok(entry.clone())
    }

    pub fn get(&mut self, principal: &str, key: &str) -> Option<LedgerRecord> {
        self.prune_expired();
        self.records
            .get(&(principal.to_string(), key.to_string()))
            .cloned()
    }

    /// Retention: terminal records older than `retention_ms` compact to
    /// tombstones; tombstones older than a further `tombstone_ms` are
    /// purged. Actions are appended like any other event.
    pub fn prune_expired(&mut self) {
        let now = now_ms();
        let keys: Vec<(String, String)> = self.records.keys().cloned().collect();
        for map_key in keys {
            let Some(record) = self.records.get(&map_key).cloned() else {
                continue;
            };
            let age = now.saturating_sub(record.updated_ms);
            match record.state {
                RecordState::Completed | RecordState::Unknown
                    if self.retention_ms > 0 && age > self.retention_ms =>
                {
                    if self
                        .append(Self::event(
                            "tombstone",
                            &record.principal,
                            &record.key,
                            vec![],
                        ))
                        .is_ok()
                    {
                        if let Some(entry) = self.records.get_mut(&map_key) {
                            entry.state = RecordState::Tombstone;
                            entry.updated_ms = now;
                        }
                    }
                }
                RecordState::Tombstone if self.tombstone_ms > 0 && age > self.tombstone_ms => {
                    if self
                        .append(Self::event(
                            "purged",
                            &record.principal,
                            &record.key,
                            vec![],
                        ))
                        .is_ok()
                    {
                        self.records.remove(&map_key);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn records(&self) -> Vec<LedgerRecord> {
        self.records.values().cloned().collect()
    }

    /// Seek helper kept for the torn-tail truncation path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn truncate_to(&self, len: u64) -> Result<(), String> {
        let file = OpenOptions::new()
            .write(true)
            .open(&self.path)
            .map_err(|err| format!("open ledger truncate: {err}"))?;
        file.set_len(len)
            .map_err(|err| format!("truncate ledger: {err}"))?;
        file.sync_all()
            .map_err(|err| format!("sync truncated ledger: {err}"))?;
        Ok(())
    }
}

/// Re-exported helper used by open() before the struct exists.
pub fn sync_parent_dir(path: &Path) {
    fsync_dir(path);
}

pub fn read_external_epoch(path: &Path) -> Option<u64> {
    read_epoch_file(path)
}

#[allow(dead_code)]
fn _seek_unused(file: &mut File) -> Result<u64, std::io::Error> {
    file.seek(SeekFrom::Start(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R2B T03 (ledger half): the epoch marks a ledger ROLLBACK. Reopening the same ledger (what an
    /// Executor restart does) keeps it; only an external epoch ahead of the header changes it. The
    /// instance id recorded with the spawn survives the reopen unchanged.
    #[test]
    fn t03_epoch_marks_rollback_and_instance_id_is_kept_per_spawn() {
        let dir = std::env::temp_dir().join(format!("r2b-ledger-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let (path, epoch) = (dir.join("ledger.jsonl"), dir.join("epoch.txt"));
        let first = {
            let mut l = Ledger::open(&path, &epoch, 0, 0).unwrap();
            l.prepare("p", "k", "h").unwrap();
            l.mark_dispatch_attempted("p", "k", None, None).unwrap();
            l.record_executing("p", "k", "exec-1", 1, "exi-one", 1, 1, 1, 1, None, None)
                .unwrap();
            l.epoch()
        };
        {
            let mut l = Ledger::open(&path, &epoch, 0, 0).unwrap();
            assert_eq!(l.epoch(), first, "a restart does not change the epoch");
            assert!(!l.rollback_detected);
            assert_eq!(
                l.get("p", "k").unwrap().executor_instance_id.as_deref(),
                Some("exi-one")
            );
        }
        std::fs::write(&epoch, format!("{}\n", first + 1)).unwrap();
        {
            let l = Ledger::open(&path, &epoch, 0, 0).unwrap();
            assert!(l.rollback_detected, "the epoch still detects a rollback");
            assert_eq!(l.epoch(), first + 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A ledger line written before R2B has no instance id: unknown, not invented.
    #[test]
    fn executing_record_without_instance_reads_as_unknown() {
        let mut records = HashMap::new();
        Ledger::apply(
            &mut records,
            &json!({"kind":"prepared","principal":"p","key":"k","payload_hash":"h"}),
        );
        Ledger::apply(
            &mut records,
            &json!({"kind":"executing","principal":"p","key":"k","session_id":"exec-1","pid":1}),
        );
        let r = &records[&("p".to_string(), "k".to_string())];
        assert_eq!(r.state, RecordState::Executing);
        assert_eq!(r.executor_instance_id, None);
    }
}
