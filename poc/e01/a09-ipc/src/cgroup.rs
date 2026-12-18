use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Capability gate for Option A (per-execution cgroup anchoring).
/// Every check must pass for `enabled` to become true; any failure
/// leaves Option B (fail-closed UNKNOWN recovery) in force. Existence
/// of files alone never enables the gate.
#[derive(Debug, Clone)]
pub struct CgroupGate {
    pub enabled: bool,
    pub root: Option<PathBuf>,
    pub failures: Vec<String>,
}

fn is_cgroup2_mount() -> bool {
    let Ok(text) = std::fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 5 && fields[4] == "/sys/fs/cgroup" && line.contains("cgroup2") {
            return true;
        }
    }
    false
}

pub fn evaluate_gate(root: Option<&Path>, workload_uid: Option<u32>) -> CgroupGate {
    let mut failures: Vec<String> = Vec::new();
    let check = |name: &str, ok: bool, detail: &str, failures: &mut Vec<String>| {
        if !ok {
            failures.push(format!("{name}: {detail}"));
        }
    };

    let Some(root) = root else {
        return CgroupGate {
            enabled: false,
            root: None,
            failures: vec!["cgroup_root: not configured (Option A unavailable)".to_string()],
        };
    };

    let canonical = match root.canonicalize() {
        Ok(path) => Some(path),
        Err(err) => {
            check("canonical_root", false, &format!("cannot canonicalize {}: {err}", root.display()), &mut failures);
            None
        }
    };
    let root_is_symlink = std::fs::symlink_metadata(root)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    check(
        "root_not_symlink",
        !root_is_symlink,
        "configured cgroup root is itself a symlink",
        &mut failures,
    );
    let under_mount = canonical
        .as_ref()
        .map(|p| p.starts_with("/sys/fs/cgroup"))
        .unwrap_or(false);
    check(
        "under_cgroup_mount",
        under_mount,
        "canonical root is not under /sys/fs/cgroup (a plain directory is not a cgroup)",
        &mut failures,
    );
    check(
        "cgroup2_mount",
        is_cgroup2_mount(),
        "no cgroup2 mount at /sys/fs/cgroup in /proc/self/mountinfo",
        &mut failures,
    );

    let euid = unsafe { libc::geteuid() };
    let (owner_ok, mode_ok, procs_ok) = match (canonical.as_ref(), under_mount.then(|| canonical.clone()).flatten()) {
        (Some(path), Some(_)) => {
            let meta = std::fs::metadata(path).ok();
            let owner_ok = meta.as_ref().map(|m| m.uid() == euid).unwrap_or(false);
            let mode_ok = meta
                .as_ref()
                .map(|m| m.permissions().mode() & 0o300 == 0o300)
                .unwrap_or(false);
            let procs_path = path.join("cgroup.procs");
            let procs_ok = std::fs::metadata(&procs_path)
                .map(|m| m.uid() == euid && m.permissions().mode() & 0o200 != 0 && m.permissions().mode() & 0o022 == 0)
                .unwrap_or(false);
            (owner_ok, mode_ok, procs_ok)
        }
        _ => (false, false, false),
    };
    check("root_owned_by_executor", owner_ok, "delegated root is not owned by the Executor euid", &mut failures);
    check("root_owner_writable", mode_ok, "delegated root lacks owner rwx", &mut failures);
    check(
        "procs_owner_only_writable",
        procs_ok,
        "cgroup.procs missing, not executor-owned, or group/world-writable",
        &mut failures,
    );

    // Probe: creating (and removing) a child cgroup proves actual
    // delegation writability, not just the look of a directory tree.
    let probe_ok = match &canonical {
        Some(path) if under_mount => {
            let probe = path.join(format!(".a09-probe-{}", std::process::id()));
            let created = std::fs::create_dir(&probe).is_ok() && probe.is_dir();
            if created {
                let _ = std::fs::remove_dir(&probe);
            }
            created
        }
        _ => false,
    };
    check("probe_create_remove", probe_ok, "cannot create/remove a probe child cgroup under the root", &mut failures);

    // Membership-integrity prerequisite: the workload must not share the
    // cgroup-admin uid with the Executor. A distinct workload uid must be
    // configured; the launcher's actual privilege drop is then proven at
    // runtime by T28 (gate here only records configurability).
    let separation_ok = match (workload_uid, &canonical) {
        (Some(wuid), Some(path)) => std::fs::metadata(path).map(|m| m.uid() != wuid).unwrap_or(false),
        _ => false,
    };
    check(
        "workload_uid_separation",
        separation_ok,
        "no distinct workload uid configured (workload would share the cgroup-admin uid)",
        &mut failures,
    );

    let enabled = failures.is_empty();
    CgroupGate {
        enabled,
        root: if enabled { canonical } else { None },
        failures,
    }
}

/// Durable identity of one anchor directory object:
/// (st_dev, st_ino, st_ctime, st_ctime_nsec). A replacement directory
/// at the same path has a different identity (new inode and/or later
/// ctime), so a persisted identity can distinguish the original kernel
/// object from any substitute. Returns None for symlinks/non-dirs.
pub fn anchor_identity(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    Some(format!(
        "{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec()
    ))
}

pub fn verify_anchor_identity(path: &str, expected: &str) -> bool {
    anchor_identity(Path::new(path)).map(|id| id == expected).unwrap_or(false)
}

/// Create and verify one per-execution anchor cgroup under the gated
/// root. Returns (path, durable_identity) or None on any failure. The
/// identity must be persisted (inside the DISPATCH_ATTEMPTED record)
/// before it is relied upon at recovery.
pub fn create_anchor(
    gate: &CgroupGate,
    principal: &str,
    key: &str,
    unique_tag: &str,
) -> Option<(String, String)> {
    if !gate.enabled {
        return None;
    }
    let root = gate.root.as_ref()?;
    let slug: String = format!("{principal}-{key}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let slug = if slug.len() > 40 { slug[..40].to_string() } else { slug };
    let path = root.join(format!("{unique_tag}-{slug}"));
    std::fs::create_dir(&path).ok()?;
    let procs = path.join("cgroup.procs");
    if !procs.exists() {
        let _ = std::fs::remove_dir(&path);
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid || meta.permissions().mode() & 0o022 != 0 {
        let _ = std::fs::remove_dir(&path);
        return None;
    }
    let identity = anchor_identity(&path)?;
    Some((path.to_string_lossy().into_owned(), identity))
}

/// Correlate a ledger record through its anchor, fail-closed:
/// returns Some(pids) only if the anchor's durable identity still
/// verifies (same kernel object, not a replacement at the same path),
/// every listed pid is active, and every pid's `/proc` cgroup path
/// matches the anchor. Empty, missing, replaced, inaccessible, or
/// ambiguous anchors return None (UNKNOWN at the caller).
pub fn correlate_anchor(anchor: &str, expected_identity: Option<&str>) -> Option<Vec<u32>> {
    let expected = expected_identity?;
    if !verify_anchor_identity(anchor, expected) {
        return None;
    }
    let text = std::fs::read_to_string(format!("{anchor}/cgroup.procs")).ok()?;
    let anchor_suffix = anchor.strip_prefix("/sys/fs/cgroup").unwrap_or(anchor);
    let mut pids = Vec::new();
    for line in text.lines() {
        let pid: u32 = line.trim().parse().ok()?;
        let info = crate::procfs::read_stat(pid).ok()?;
        if !info.is_active() {
            continue;
        }
        let member_cgroup = crate::procfs::cgroup_path_of(pid)?;
        if member_cgroup != anchor_suffix && member_cgroup != anchor {
            return None;
        }
        pids.push(pid);
    }
    if pids.is_empty() {
        None
    } else {
        Some(pids)
    }
}
