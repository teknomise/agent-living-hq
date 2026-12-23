//! R4: which processes belong to an execution, with real process trees below this test process.
//! The tests share the subreaper on purpose, as executions share the Executor.

use agent_hq_backend::cancellation::{cancel_tree, TerminalStatus};
use agent_hq_backend::session::{is_never_created, OwnedSession};
use std::time::{Duration, Instant};

const GRACE: Duration = Duration::from_millis(1500);

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|s| !s.contains(") Z "))
        .unwrap_or(false)
}

fn kill(pid: u32) {
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
}

fn bash(script: &str) -> OwnedSession {
    OwnedSession::spawn_tokio("/bin/bash", &["-c", script]).expect("spawn")
}

fn file(name: &str) -> String {
    format!("/tmp/r4-{}-{name}", std::process::id())
}

/// The pid the script wrote.
async fn pid_in(name: &str) -> u32 {
    let path = file(name);
    let t0 = Instant::now();
    loop {
        if let Some(pid) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            let _ = std::fs::remove_file(&path);
            return pid;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "{path}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `command &` in its own session: its shell is gone before anybody looks.
fn orphan(name: &str) -> String {
    format!(
        "setsid bash -c 'sleep 291 & echo $! > {}' >/dev/null 2>&1 </dev/null; ",
        file(name)
    )
}

/// T04, T11: two executions side by side, each with an orphan nobody saw being started. Stopping
/// one finds its own orphan only, and signals nothing of the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t04_t11_orphans_are_found_and_never_mixed_up() {
    let mut a = bash(&(orphan("a") + "sleep 292 & wait"));
    let mut b = bash(&(orphan("b") + "sleep 293 & wait"));
    let (pa, pb) = (pid_in("a").await, pid_in("b").await);
    let members_b: Vec<u32> = b.census().unwrap().iter().map(|p| p.pid).collect();
    assert!(members_b.contains(&b.root_pid));

    let ra = cancel_tree(&mut a, GRACE).await;
    assert_eq!(ra.status, TerminalStatus::EscapeDetected, "{ra:?}");
    assert_eq!((ra.escaped, ra.unattributed), (vec![pa], vec![]));
    assert!(alive(pa) && alive(pb), "orphans are not signalled");
    assert!(members_b.iter().all(|p| alive(*p)), "b is untouched");
    assert_eq!(b.track_ancestry().unwrap(), 1, "b still has only its own");

    // a becomes clean although b and its orphan go on
    kill(pa);
    let again = cancel_tree(&mut a, GRACE).await;
    assert_eq!(
        again.status,
        TerminalStatus::VerifiedCleanWithinSession,
        "{again:?}"
    );
    assert!(alive(pb) && members_b.iter().all(|p| alive(*p)));
    let rb = cancel_tree(&mut b, GRACE).await;
    kill(pb);
    assert_eq!(rb.status, TerminalStatus::EscapeDetected, "{rb:?}");
    assert_eq!(rb.escaped, vec![pb]);
}

/// T02: the root ends with success; its background process in the same session is cleaned up before
/// the execution counts as clean.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t02_a_finished_root_does_not_hide_its_session() {
    let mut s = bash(&format!(
        "sleep 296 >/dev/null 2>&1 </dev/null & echo $! > {}",
        file("bg")
    ));
    let bg = pid_in("bg").await;
    let t0 = Instant::now();
    while s.try_wait_direct().unwrap().is_none() {
        assert!(t0.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(alive(bg));
    let r = cancel_tree(&mut s, GRACE).await;
    assert_eq!(
        r.status,
        TerminalStatus::VerifiedCleanWithinSession,
        "{r:?}"
    );
    assert!(r.direct_exit.unwrap().success && !alive(bg));
}

/// T13: only an error before the process exists proves that none was created.
#[test]
fn r4_t13_a_missing_program_is_proof_that_nothing_ran() {
    let err = OwnedSession::spawn_pty("/nonexistent/runtime", &[], 24, 80)
        .err()
        .expect("must not start");
    assert!(is_never_created(&err), "{err}");
    assert!(!is_never_created(&std::io::Error::other("stage=posture")));
}
