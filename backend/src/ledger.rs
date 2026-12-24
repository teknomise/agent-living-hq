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
    /// E04.06: the Control Plane closed this id before any command used it. Nothing ran for it and
    /// nothing ever will: a late command with this id is refused.
    Voided,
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
            RecordState::Voided => "VOIDED",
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
            "VOIDED" => RecordState::Voided,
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
    /// E04.02: phase, report and exit as the Executor that owned the process saw them at the end.
    /// `Null` = never recorded. A successor can hand this on; it cannot make one up.
    pub end: Value,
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
    length_path: PathBuf,
    epoch: u64,
    pub rollback_detected: bool,
    records: HashMap<(String, String), LedgerRecord>,
    retention_ms: u64,
    tombstone_ms: u64,
    /// E04.06: which ledger this is. Drawn once, kept in the file.
    ledger_id: String,
    /// Valid lines in the file. Only grows, so a smaller number means an older copy was put back.
    entries: u64,
    /// `marks[n - 1]` sums up the first `n` lines, in order. Two copies of one ledger that went
    /// different ways have the same identity and different marks.
    marks: Vec<String>,
    /// Newest `created_ms` among purged records: about anything older, absence says nothing.
    purged_until_ms: u64,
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

/// How many lines the ledger had, kept outside it: an older copy that is put back is then shorter
/// than it was, even when nothing happened between that copy and the last command (E04.06).
fn length_path(external_epoch_path: &Path) -> PathBuf {
    external_epoch_path.with_extension("entries")
}

/// Fixed width, in place: a torn write cannot leave a shorter file, and no directory changes.
fn write_length(path: &Path, entries: u64) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|err| format!("open ledger length: {err}"))?;
    file.write_all(format!("{entries:020}\n").as_bytes())
        .and_then(|()| file.sync_data())
        .map_err(|err| format!("write ledger length: {err}"))
}

/// Store the epoch after `epoch`. Without that being certain the ledger is not opened.
fn next_epoch(path: &Path, epoch: u64) -> Result<u64, String> {
    write_epoch_file(path, epoch + 1);
    if read_epoch_file(path) != Some(epoch + 1) {
        return Err("the new ledger epoch could not be stored".into());
    }
    Ok(epoch + 1)
}

fn next_mark(marks: &[String], line: &str) -> String {
    let before = marks.last().map_or("", String::as_str);
    fnv1a_hex(format!("{before}\n{line}").as_bytes())
}

fn new_ledger_id() -> std::io::Result<String> {
    let mut buf = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut buf)?;
    let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("led-{hex}"))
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
        let length_path = length_path(external_epoch_path);
        let known_length = read_epoch_file(&length_path);
        let mut epoch: u64;
        let mut rollback_detected = false;
        let mut records: HashMap<(String, String), LedgerRecord> = HashMap::new();
        let (mut ledger_id, mut entries, mut purged_until_ms) = (String::new(), 0u64, 0u64);
        let mut marks: Vec<String> = Vec::new();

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
                        if value["kind"] == "identity" {
                            ledger_id = value["ledger_id"].as_str().unwrap_or("").to_string();
                        } else if index == 0 {
                            header_epoch = value.get("epoch").and_then(|v| v.as_u64());
                        } else if let Some(old) = Self::apply(&mut records, &value) {
                            purged_until_ms = purged_until_ms.max(old.created_ms);
                        }
                        entries += 1;
                        marks.push(next_mark(&marks, line));
                        good_bytes += raw_line.len();
                        if is_last && !ends_with_newline {
                            // Only the newline is missing. Without it the next record would be
                            // written onto this line, and the ledger could not be read again.
                            let mut file = OpenOptions::new()
                                .append(true)
                                .open(path)
                                .map_err(|err| format!("open ledger tail: {err}"))?;
                            file.write_all(b"\n")
                                .and_then(|()| file.sync_all())
                                .map_err(|err| format!("complete ledger tail: {err}"))?;
                        }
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
            if known_length.is_some_and(|known| entries < known) {
                // An older copy. From here on it is another ledger than the one commands were sent to.
                rollback_detected = true;
                epoch = next_epoch(external_epoch_path, epoch)?;
            }
        } else {
            epoch = external_epoch.unwrap_or(1);
            if known_length.is_some() {
                // There was a ledger and it is gone. Should a copy of it come back, it must not pass
                // for the ledger that commands were sent to.
                epoch = next_epoch(external_epoch_path, epoch)?;
            }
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
            entries = 1;
            marks.push(next_mark(&marks, &header));
            fsync_dir(path);
            if read_epoch_file(external_epoch_path).is_none() {
                write_epoch_file(external_epoch_path, epoch);
            }
        }

        let mut ledger = Self {
            path: path.to_path_buf(),
            length_path,
            ledger_id,
            entries,
            marks,
            purged_until_ms,
            epoch,
            rollback_detected,
            records,
            retention_ms,
            tombstone_ms,
            _lock_file: lock_file,
            lock_ancestry,
            lock_dev,
            lock_ino,
        };
        if ledger.ledger_id.is_empty() {
            // A new ledger, or one from before E04.06.
            let id = new_ledger_id().map_err(|err| format!("ledger identity: {err}"))?;
            let mut obj = Map::new();
            obj.insert("kind".into(), json!("identity"));
            obj.insert("ledger_id".into(), json!(id));
            ledger.append(obj)?;
            ledger.ledger_id = id;
        } else if known_length != Some(ledger.entries) {
            write_length(&ledger.length_path, ledger.entries)?;
        }
        Ok(ledger)
    }

    /// This ledger, whatever its epoch.
    pub fn id(&self) -> &str {
        &self.ledger_id
    }

    /// Names this ledger including its rollback epoch. A command is bound to it before it is sent.
    pub fn reference(&self) -> String {
        format!("{}/{}", self.ledger_id, self.epoch)
    }

    /// What the Control Plane needs to judge whether "no record" is proof (E04.06).
    pub fn facts(&self) -> Value {
        json!({
            "ref": self.reference(),
            "entries": self.entries,
            "head": self.marks.last(),
            "purged_until_ms": self.purged_until_ms,
            "rollback_detected": self.rollback_detected,
        })
    }

    /// Whether this ledger still starts with exactly what it held when `entries` / `head` were read.
    /// An older copy that was put back does not, however much it has grown since.
    pub fn continues(&self, entries: u64, head: &str) -> bool {
        let at = usize::try_from(entries).ok().and_then(|n| n.checked_sub(1));
        at.and_then(|i| self.marks.get(i))
            .is_some_and(|m| m == head)
    }

    /// Close a command id if nothing has used it: afterwards it can never run. Returns the record
    /// that holds the id now, whatever it is.
    pub fn void_if_absent(&mut self, principal: &str, id: &str) -> Result<LedgerRecord, String> {
        self.prune_expired();
        let slot = (principal.to_string(), id.to_string());
        if !self.records.contains_key(&slot) {
            let mut line = Self::event("voided", principal, id, vec![]);
            self.append(line.clone())?;
            line.insert("ts_ms".into(), json!(now_ms()));
            Self::apply(&mut self.records, &Value::Object(line));
        }
        Ok(self.records[&slot].clone())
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

    /// Replay one line. Returns the record a `purged` line removed.
    fn apply(
        records: &mut HashMap<(String, String), LedgerRecord>,
        value: &Value,
    ) -> Option<LedgerRecord> {
        let get_str = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or("");
        let principal = get_str("principal").to_string();
        let key = get_str("key").to_string();
        if principal.is_empty() || key.is_empty() {
            return None;
        }
        let map_key = (principal.clone(), key.clone());
        match get_str("kind") {
            kind @ ("prepared" | "voided") => {
                records.insert(
                    map_key,
                    LedgerRecord {
                        principal,
                        key,
                        payload_hash: get_str("payload_hash").to_string(),
                        state: if kind == "voided" {
                            RecordState::Voided
                        } else {
                            RecordState::Prepared
                        },
                        session_id: None,
                        generation: 0,
                        pid: None,
                        starttime: None,
                        sid: None,
                        pgid: None,
                        anchor: None,
                        anchor_id: None,
                        outcome: None,
                        end: Value::Null,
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
                    record.end = value.get("end").cloned().unwrap_or(Value::Null);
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
            "purged" => return records.remove(&map_key),
            _ => {}
        }
        None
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
        self.entries += 1;
        self.marks.push(next_mark(&self.marks, &line));
        write_length(&self.length_path, self.entries)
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
            if existing.payload_hash != hash && existing.state != RecordState::Voided {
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
            end: Value::Null,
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
        self.record_end(principal, key, completed, outcome, Value::Null)
    }

    pub fn record_end(
        &mut self,
        principal: &str,
        key: &str,
        completed: bool,
        outcome: &str,
        end: Value,
    ) -> Result<LedgerRecord, String> {
        self.append(Self::event(
            if completed { "completed" } else { "unknown" },
            principal,
            key,
            vec![
                ("outcome", Value::String(outcome.to_string())),
                ("end", end.clone()),
            ],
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
        entry.end = end;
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
                        self.purged_until_ms = self.purged_until_ms.max(record.created_ms);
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

    fn temp(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("e0406-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        (dir.join("ledger.jsonl"), dir.join("epoch.txt"), dir)
    }

    /// E04.06 T15: the identity survives a reopen, is added to an older ledger, differs in a new
    /// one, and the number of entries never shrinks unless an older copy is put back.
    #[test]
    fn a_ledger_can_be_told_from_a_new_one_and_from_an_older_copy() {
        let (path, epoch, dir) = temp("identity");
        let open = || Ledger::open(&path, &epoch, 0, 0).unwrap();
        // As written before E04.06: a header and nothing else.
        let header = json!({"kind": "header", "epoch": 1});
        let line = signed_line(header.as_object().unwrap().clone());
        std::fs::write(&path, format!("{line}\n")).unwrap();
        let first = open().facts();
        assert!(first["ref"].as_str().unwrap().starts_with("led-"));
        assert_eq!(open().facts(), first, "reopening changes nothing");
        let copy = std::fs::read(&path).unwrap();
        open().prepare("p", "k", "h").unwrap();
        let later = open().facts();
        assert_eq!(later["ref"], first["ref"]);
        assert!(later["entries"].as_u64() > first["entries"].as_u64());
        std::fs::write(&path, &copy).unwrap();
        let back = open();
        assert!(back.rollback_detected);
        assert_ne!(back.facts()["ref"], first["ref"], "not the ledger it was");
        assert_eq!(back.facts()["entries"], first["entries"], "shorter again");
        let named = back.reference();
        drop(back);
        assert_eq!(
            open().reference(),
            named,
            "noticed once, not at every start"
        );
        open().prepare("p", "k2", "h").unwrap();
        std::fs::write(&path, &copy).unwrap();
        assert_ne!(open().reference(), named, "a second time");
        std::fs::remove_file(&path).unwrap();
        let named = Ledger::open(&path, &epoch, 0, 0).unwrap().reference();
        assert_ne!(json!(named), first["ref"], "another ledger");
        // Lost, started anew, and then a copy of the lost one comes back, no shorter than the
        // new one: still not the ledger commands were sent to.
        std::fs::write(&path, &copy).unwrap();
        open().prepare("p", "k", "h").unwrap();
        let (bound, copy) = (open().facts(), std::fs::read(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        drop(open());
        std::fs::write(&path, copy).unwrap();
        assert_eq!(open().facts()["entries"], bound["entries"]);
        assert_ne!(open().facts()["ref"], bound["ref"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N6: the last line is whole and only its newline is missing. The next record starts a line of
    /// its own, and the ledger can be opened again.
    #[test]
    fn a_missing_final_newline_does_not_spoil_the_ledger() {
        let (path, epoch, dir) = temp("newline");
        let open = || Ledger::open(&path, &epoch, 0, 0).unwrap();
        open().prepare("p", "k", "h").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.trim_end()).unwrap();
        let mut l = open();
        assert!(!l.rollback_detected && l.get("p", "k").is_some());
        l.prepare("p", "k2", "h").unwrap();
        drop(l);
        assert!(open().get("p", "k2").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// E04.06: a voided id never runs, also after a reopen; a used id cannot be voided.
    #[test]
    fn a_voided_command_is_closed_for_good() {
        let (path, epoch, dir) = temp("void");
        {
            let mut l = Ledger::open(&path, &epoch, 0, 0).unwrap();
            let late = l.void_if_absent("p", "late").unwrap();
            assert_eq!(late.state, RecordState::Voided);
            l.prepare("p", "used", "h").unwrap();
            let used = l.void_if_absent("p", "used").unwrap();
            assert_eq!(used.state, RecordState::Prepared);
        }
        let mut l = Ledger::open(&path, &epoch, 0, 0).unwrap();
        for hash in ["", "h"] {
            assert!(matches!(
                l.prepare("p", "late", hash).unwrap(),
                ClaimOutcome::Existing(r) if r.state == RecordState::Voided
            ));
        }
        assert!(matches!(
            l.mark_dispatch_attempted("p", "late", None, None).unwrap(),
            DispatchOutcome::Already(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// E04.06: a purged record leaves a trace, so its absence is never taken for "never here".
    #[test]
    fn purging_is_remembered() {
        let (path, epoch, dir) = temp("purge");
        {
            let mut l = Ledger::open(&path, &epoch, 1, 1).unwrap();
            l.prepare("p", "k", "h").unwrap();
            l.record_terminal("p", "k", true, "done").unwrap();
            for _ in 0..2 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                l.prune_expired();
            }
            assert!(l.get("p", "k").is_none());
            assert!(l.facts()["purged_until_ms"].as_u64().unwrap() > 0);
        }
        let l = Ledger::open(&path, &epoch, 0, 0).unwrap();
        assert!(l.facts()["purged_until_ms"].as_u64().unwrap() > 0);
        let _ = std::fs::remove_dir_all(dir);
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
