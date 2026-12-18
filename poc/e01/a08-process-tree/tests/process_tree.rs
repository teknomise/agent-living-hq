use agent_hq_a08_poc::cancellation::{cancel_tree, TerminalStatus};
use agent_hq_a08_poc::pidfd;
use agent_hq_a08_poc::procfs;
use agent_hq_a08_poc::session::{OwnedSession, Transport};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const FIXTURE: &str = env!("CARGO_BIN_EXE_fixture");
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn workspace(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "agent-hq-a08-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create test workspace");
    dir
}

fn read_ready(path: &std::path::Path) -> Vec<(String, u32, u64)> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut entries = Vec::new();
            for line in text.lines() {
                let mut role = String::new();
                let mut pid = 0u32;
                let mut starttime = 0u64;
                for token in line.split_whitespace() {
                    if let Some(v) = token.strip_prefix("pid=") {
                        pid = v.parse().unwrap_or(0);
                    } else if let Some(v) = token.strip_prefix("starttime=") {
                        starttime = v.parse().unwrap_or(0);
                    } else if role.is_empty() {
                        role = token.to_string();
                    }
                }
                if pid != 0 {
                    entries.push((role, pid, starttime));
                }
            }
            if !entries.is_empty() {
                return entries;
            }
        }
        if std::time::Instant::now() >= deadline {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn register_entries(session: &mut OwnedSession, entries: &[(String, u32, u64)]) {
    for (_, pid, _starttime) in entries {
        if *pid == session.root_pid {
            continue;
        }
        if let Ok(Some(info)) = procfs::read_stat_optional(*pid) {
            session.register_descendant(info);
        }
    }
}

fn census_pids(session: &OwnedSession) -> HashSet<u32> {
    session
        .census()
        .map(|members| members.into_iter().map(|m| m.pid).collect())
        .unwrap_or_default()
}

fn spawn_tree(mode: &str, tag: &str) -> TestResult2 {
    let dir = workspace(tag);
    let ready = dir.to_str().expect("utf8 workspace").to_string();
    let mut session = OwnedSession::spawn_tokio(FIXTURE, &[mode, &ready])?;
    let entries = read_ready(&dir.join("root.ready"));
    register_entries(&mut session, &entries);
    Ok((session, dir, entries))
}

type TestResult2 = Result<(OwnedSession, PathBuf, Vec<(String, u32, u64)>), Box<dyn std::error::Error>>;

fn assert_posture(session: &OwnedSession) {
    assert_eq!(session.sid, session.root_pid as i32, "session id must equal root pid");
    assert_eq!(session.pgid, session.root_pid as i32, "pgid must equal root pid");
    let info = procfs::read_stat(session.root_pid).expect("root must be in /proc");
    assert_eq!(info.session, session.root_pid as i32);
    assert_eq!(info.pgrp, session.root_pid as i32);
    assert_eq!(info.starttime, session.root_starttime);
}

#[tokio::test]
async fn t01_spawn_posture_both_transports() -> TestResult {
    // Tokio transport.
    let mut session = OwnedSession::spawn_tokio(FIXTURE, &["park"])?;
    assert_eq!(session.transport, Transport::Tokio);
    assert_posture(&session);
    assert!(session.census()?.iter().any(|m| m.pid == session.root_pid));
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.direct_child_reaped && report.session_empty);
    assert!(report.io_end_observed && report.io_workers_joined);

    // PTY transport: portable-pty is expected to make the child a
    // session leader; the same readback must prove it.
    let mut session = OwnedSession::spawn_pty(FIXTURE, &["park"], 24, 80)?;
    assert_eq!(session.transport, Transport::Pty);
    assert_posture(&session);
    assert!(session.census()?.iter().any(|m| m.pid == session.root_pid));
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.direct_child_reaped && report.session_empty);
    assert!(report.io_end_observed && report.io_workers_joined);
    Ok(())
}

#[tokio::test]
async fn t02_multiple_descendants_setpgid() -> TestResult {
    let (mut session, dir, entries) = spawn_tree("tree2", "t02")?;
    assert_posture(&session);
    let entry_pids: HashSet<u32> = entries.iter().map(|e| e.1).collect();
    assert!(entry_pids.len() >= 4, "expected root + A + branch + great-grandchild, got {entries:?}");
    let census = census_pids(&session);
    for pid in &entry_pids {
        assert!(census.contains(pid), "census by SID must contain pid {pid}");
    }
    // The branch descendant moved itself to its own group (same session).
    let branch = entries.iter().find(|e| e.0 == "branch").expect("branch entry");
    let branch_info = procfs::read_stat(branch.1)?;
    assert_ne!(branch_info.pgrp, session.pgid);
    assert_eq!(branch_info.session, session.sid);

    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.session_empty);
    Ok(())
}

#[tokio::test]
async fn t03_orphaned_descendant_detected_and_cleaned() -> TestResult {
    let (mut session, dir, entries) = spawn_tree("orphan", "t03")?;
    let grandchild = entries
        .iter()
        .find(|e| e.1 != session.root_pid)
        .expect("grandchild entry")
        .clone();

    // Root exits on its own; reap it through the owned handle.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut root_exit = None;
    while std::time::Instant::now() < deadline {
        if let Some(exit) = session.try_wait_direct()? {
            root_exit = Some(exit);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let root_exit = root_exit.expect("root must exit by itself in orphan mode");
    assert_eq!(root_exit.code, Some(0));

    // The orphan is still detected through the session census even
    // though its parent link to our root is gone.
    let census = census_pids(&session);
    assert!(census.contains(&grandchild.1), "orphaned grandchild must remain in session census");
    assert!(!census.contains(&session.root_pid), "reaped root must not be in census");

    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.direct_child_reaped && report.session_empty);
    assert_eq!(report.direct_exit.as_ref().and_then(|e| e.code), Some(0));
    Ok(())
}

#[tokio::test]
async fn t04_descendant_ignores_graceful() -> TestResult {
    let (mut session, dir, _entries) = spawn_tree("ignore-tree", "t04")?;
    let started = std::time::Instant::now();
    let report = cancel_tree(&mut session, Duration::from_millis(500)).await;
    let elapsed = started.elapsed();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.session_empty && report.direct_child_reaped);
    assert!(elapsed >= Duration::from_millis(450), "grace period must elapse first: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(10), "forced cleanup must stay bounded: {elapsed:?}");
    Ok(())
}

#[tokio::test]
async fn t05_unrelated_sentinel_survives() -> TestResult {
    // Sentinel: spawned directly by the test process, never in the tree session.
    let mut sentinel = tokio::process::Command::new(FIXTURE)
        .arg("park")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let sentinel_pid = sentinel.id().expect("sentinel pid");
    let sentinel_info = procfs::read_stat(sentinel_pid)?;

    let (mut session, dir, _entries) = spawn_tree("tree1", "t05")?;
    assert_ne!(sentinel_info.session, session.sid, "sentinel must be in a different session");
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;

    // Sentinel identity pin: same pid + same starttime, still running.
    let sentinel_after = procfs::read_stat(sentinel_pid)?;
    let sentinel_alive = sentinel_after.starttime == sentinel_info.starttime
        && sentinel_after.session == sentinel_info.session
        && matches!(sentinel.try_wait(), Ok(None));

    // Separate cleanup of the sentinel only, after recording survival.
    let _ = sentinel.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), sentinel.wait()).await;
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(sentinel_alive, "unrelated sentinel must survive tree cancellation");
    Ok(())
}

#[tokio::test]
async fn t06_concurrent_cancellation_idempotent() -> TestResult {
    let (session, dir, _entries) = spawn_tree("tree1", "t06")?;
    let shared = std::sync::Arc::new(tokio::sync::Mutex::new(session));
    let first = {
        let shared = std::sync::Arc::clone(&shared);
        tokio::spawn(async move {
            let mut guard = shared.lock().await;
            cancel_tree(&mut guard, Duration::from_secs(2)).await
        })
    };
    let second = {
        let shared = std::sync::Arc::clone(&shared);
        tokio::spawn(async move {
            let mut guard = shared.lock().await;
            cancel_tree(&mut guard, Duration::from_secs(2)).await
        })
    };
    let report_a = first.await?;
    let report_b = second.await?;
    let report_c = {
        let mut guard = shared.lock().await;
        cancel_tree(&mut guard, Duration::from_secs(2)).await
    };
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(report_a.status, TerminalStatus::VerifiedCleanWithinSession);
    assert_eq!(report_b.status, report_a.status);
    assert_eq!(report_c.status, report_a.status);
    assert_eq!(report_b.direct_exit, report_a.direct_exit);
    assert_eq!(report_c.direct_exit, report_a.direct_exit);
    Ok(())
}

#[tokio::test]
async fn t07_terminal_predicates_independent() -> TestResult {
    let (mut session, dir, _entries) = spawn_tree("tree1", "t07")?;
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let _ = std::fs::remove_dir_all(&dir);
    // Each predicate is asserted on its own, not inferred from another.
    assert!(report.direct_child_reaped, "direct child must be reaped");
    assert!(report.session_empty, "session census must be empty");
    assert!(report.io_end_observed, "pipe EOF must be observed");
    assert!(report.io_workers_joined, "IO workers must be joined");
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    let exit = report.direct_exit.expect("direct exit must be recorded");
    assert!(!exit.success, "parked root terminated by SIGTERM must not report success");
    assert!(exit.signal.is_some(), "direct exit must carry its terminating signal");
    Ok(())
}

#[tokio::test]
async fn t08_descendant_holds_pipes() -> TestResult {
    let (mut session, dir, _entries) = spawn_tree("tree1-write", "t08")?;
    // Grandchild inherited the root's piped stdout and is parked holding
    // it open: EOF cannot have been observed yet.
    assert!(!session.tokio_io_finished(), "drains must still be open while grandchild lives");

    let started = std::time::Instant::now();
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let elapsed = started.elapsed();
    let stdout = session.stdout_text();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.io_end_observed, "EOF must arrive only after group termination");
    assert!(report.io_workers_joined);
    assert!(stdout.contains("GRANDCHILD_MARKER"), "marker must be drained, got: {stdout:?}");
    assert!(elapsed < Duration::from_secs(10), "bounded cleanup must complete: {elapsed:?}");
    Ok(())
}

#[tokio::test]
async fn t09_cancellation_total_deadline() -> TestResult {
    let (mut session, dir, _entries) = spawn_tree("ignore-tree", "t09")?;
    let started = std::time::Instant::now();
    let report = cancel_tree(&mut session, Duration::from_millis(300)).await;
    let elapsed = started.elapsed();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(elapsed >= Duration::from_millis(250), "grace must elapse: {elapsed:?}");
    assert!(
        elapsed < Duration::from_secs(10),
        "total cancellation must stay within grace+force+reap bounds: {elapsed:?}"
    );
    Ok(())
}

#[tokio::test]
async fn t10_partial_spawn_failure() -> TestResult {
    let (mut session, dir, entries) = spawn_tree("partial-fail", "t10")?;
    // Root already exited nonzero after failing the second spawn; the
    // first grandchild (from its ready file) remains in the session.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut root_exit = None;
    while std::time::Instant::now() < deadline {
        if let Some(exit) = session.try_wait_direct()? {
            root_exit = Some(exit);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let root_exit = root_exit.expect("partial-failure root must have exited");
    assert_eq!(root_exit.code, Some(7));
    let census = census_pids(&session);
    assert!(
        entries.iter().any(|e| e.1 != session.root_pid && census.contains(&e.1)),
        "first grandchild must remain detectable after root failure"
    );

    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert_eq!(report.direct_exit.as_ref().and_then(|e| e.code), Some(7));
    Ok(())
}

#[tokio::test]
async fn t11_setsid_escape_survives_session_cancel() -> TestResult {
    let (mut session, dir, entries) = spawn_tree("setsid-tree", "t11")?;
    let escapee_entry = entries
        .iter()
        .find(|e| e.1 != session.root_pid)
        .expect("escapee entry")
        .clone();
    let escapee_pid = escapee_entry.1;
    let escapee_before = procfs::read_stat(escapee_pid)?;
    assert_ne!(escapee_before.session, session.sid, "escapee must be in its own session");
    assert_eq!(escapee_before.starttime, escapee_entry.2);

    // Short IO bound: the escapee holds the inherited stdout pipe open,
    // so EOF cannot be observed during the session cancellation.
    session.io_timeout = Duration::from_secs(1);
    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    assert_eq!(report.status, TerminalStatus::EscapeDetected);
    assert!(report.direct_child_reaped && report.session_empty);
    assert!(report.escaped.contains(&escapee_pid));
    assert!(!report.io_end_observed, "pipe EOF must stay pending while escapee lives");

    // Escapee survived the session cancellation (by design of the boundary).
    let escapee_mid = procfs::read_stat(escapee_pid)?;
    assert_eq!(escapee_mid.starttime, escapee_before.starttime);
    assert!(escapee_mid.is_active());

    // Separate harness cleanup of the escapee via its pinned pidfd identity.
    pidfd::signal_verified(&escapee_before, libc::SIGKILL).expect("kill escapee via pidfd");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match procfs::read_stat_optional(escapee_pid) {
            Ok(None) => break,
            Ok(Some(_)) => {
                if std::time::Instant::now() >= deadline {
                    panic!("escapee did not disappear within bound");
                }
            }
            Err(err) => panic!("reading escapee during cleanup: {err}"),
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Now the pipe reaches EOF and the refreshed outcome is clean.
    let (eof, joined) = session.finish_io().await;
    assert!(eof && joined, "EOF and worker join must complete after escapee death");
    let final_report = session.refresh_outcome();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(final_report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(final_report.io_end_observed && final_report.io_workers_joined);
    assert!(final_report.escaped.is_empty());
    Ok(())
}

#[tokio::test]
async fn t12_setpgid_escape_detected_via_session() -> TestResult {
    let (mut session, dir, entries) = spawn_tree("setpgid-tree", "t12")?;
    let escapee = entries
        .iter()
        .find(|e| e.1 != session.root_pid)
        .expect("setpgid descendant entry")
        .clone();
    let before = procfs::read_stat(escapee.1)?;
    assert_ne!(before.pgrp, session.pgid, "descendant must have left the root group");
    assert_eq!(before.session, session.sid, "descendant must remain in the owned session");
    let census = census_pids(&session);
    assert!(census.contains(&escapee.1), "session census must still find the moved descendant");

    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.status, TerminalStatus::VerifiedCleanWithinSession);
    assert!(report.session_empty && report.direct_child_reaped);
    Ok(())
}
