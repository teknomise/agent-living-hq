//! R2A F9: a cancellation must not be reported clean while a descendant that left the session
//! (`setsid`) is still alive. No Executor, no database: the process-tree primitives directly.
//!
//! What this does NOT prove (E04.02 / E04.05): a process that was already reparented away from the
//! tree before any scan, or anything that needs a verified cgroup boundary.

use agent_hq_backend::cancellation::{cancel_tree, TerminalStatus};
use agent_hq_backend::session::OwnedSession;
use std::time::Duration;

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|s| !s.contains(") Z "))
        .unwrap_or(false)
}

fn ignores_term(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("SigIgn:"))
        .and_then(|m| u64::from_str_radix(m.trim(), 16).ok())
        .is_some_and(|mask| mask & (1 << (libc::SIGTERM - 1)) != 0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn descendant_that_left_the_session_blocks_a_clean_report_until_it_is_gone() {
    // The shell stays alive (`wait`), so the sleeper's parent chain still leads to the session.
    let mut session = OwnedSession::spawn_tokio(
        "/bin/bash",
        &["-c", "setsid sleep 297 >/dev/null 2>&1 </dev/null & wait"],
    )
    .expect("spawn");
    // let the shell fork and setsid
    let mut tracked = 0;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        tracked = session.track_ancestry().expect("ancestry scan");
        if tracked > 0 {
            break;
        }
    }
    assert_eq!(
        tracked, 1,
        "the escaped sleeper must be tracked by its parent chain"
    );
    let escapee = session
        .known_descendants()
        .iter()
        .find(|p| p.session != session.sid)
        .expect("escapee")
        .clone();
    assert_ne!(escapee.session, session.sid, "it really left the session");
    assert!(alive(escapee.pid));

    // The session members are terminated; the escapee is NOT killed (ownership/containment is not
    // proven), and the report must not claim a clean boundary.
    let report = cancel_tree(&mut session, Duration::from_millis(1500)).await;
    assert_eq!(report.status, TerminalStatus::EscapeDetected, "{report:?}");
    assert!(report.escaped.contains(&escapee.pid), "{report:?}");
    assert!(
        alive(escapee.pid),
        "an unverifiable process is not killed by HQ"
    );

    // Once the descendant is gone, a repeated cancellation can prove the boundary empty.
    unsafe { libc::kill(escapee.pid as i32, libc::SIGKILL) };
    for _ in 0..50 {
        if !alive(escapee.pid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let again = cancel_tree(&mut session, Duration::from_millis(1500)).await;
    assert_eq!(
        again.status,
        TerminalStatus::VerifiedCleanWithinSession,
        "{again:?}"
    );
    assert!(again.escaped.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_without_escapees_is_still_reported_clean() {
    let mut session =
        OwnedSession::spawn_tokio("/bin/bash", &["-c", "sleep 297 & wait"]).expect("spawn");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tracked = session.track_ancestry().expect("ancestry scan");
    assert_eq!(tracked, 0, "members of the session are not escapees");
    let report = cancel_tree(&mut session, Duration::from_millis(1500)).await;
    assert_eq!(
        report.status,
        TerminalStatus::VerifiedCleanWithinSession,
        "{report:?}"
    );
}

/// The descendant is still an ordinary member when the cancellation scans and signals, and leaves
/// the session afterwards. It was seen, so it must not be forgotten.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn descendant_that_leaves_the_session_during_the_cancellation_is_not_reported_clean() {
    let mut session = OwnedSession::spawn_tokio(
        "/bin/bash",
        &[
            "-c",
            "(trap '' TERM; sleep 1.2; exec setsid sleep 297) >/dev/null 2>&1 </dev/null & wait",
        ],
    )
    .expect("spawn");
    // Wait until the trap is set: before it, the stop would truthfully end the process.
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(20)).await;
        if session
            .census()
            .unwrap()
            .iter()
            .any(|p| ignores_term(p.pid))
        {
            break;
        }
    }
    let outside = session.track_ancestry().expect("ancestry scan");
    assert_eq!(outside, 0, "nothing has left the session yet");
    let report = cancel_tree(&mut session, Duration::from_millis(3000)).await;
    let survivors: Vec<u32> = report
        .escaped
        .iter()
        .copied()
        .filter(|p| alive(*p))
        .collect();
    for pid in &survivors {
        unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
    }
    assert_eq!(report.status, TerminalStatus::EscapeDetected, "{report:?}");
    assert_eq!(survivors.len(), 1, "{report:?}");
}
