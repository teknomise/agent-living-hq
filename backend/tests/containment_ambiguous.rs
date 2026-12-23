//! R4 T06: an orphan that threw its environment away. A test binary of its own: an orphan of unknown
//! origin concerns every execution of the process that adopted it.

use agent_hq_backend::cancellation::{cancel_tree, TerminalStatus};
use agent_hq_backend::session::OwnedSession;
use std::time::Duration;

const GRACE: Duration = Duration::from_millis(1500);

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|s| !s.contains(") Z "))
        .unwrap_or(false)
}

fn bash(script: &str) -> OwnedSession {
    OwnedSession::spawn_tokio("/bin/bash", &["-c", script]).expect("spawn")
}

/// It cannot be attributed. It is not signalled, and no execution that was running when it appeared
/// is called clean before it is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t06_an_orphan_of_unknown_origin_is_ambiguous() {
    let file = format!("/tmp/r4-{}-unknown", std::process::id());
    let mut b = bash("sleep 295 & wait");
    let mut a = bash(&format!(
        "setsid bash -c 'env -i sleep 291 & echo $! > {file}' >/dev/null 2>&1 </dev/null; \
         sleep 294 & wait"
    ));
    let mut orphan = 0;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(20)).await;
        if let Ok(pid) = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .trim()
            .parse()
        {
            orphan = pid;
            break;
        }
    }
    let _ = std::fs::remove_file(&file);
    assert!(alive(orphan));
    // The pid is written right after the fork: wait until the environment is really gone.
    let mut bare = false;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(20)).await;
        bare = std::fs::read(format!("/proc/{orphan}/environ")).is_ok_and(|e| e.is_empty());
        if bare {
            break;
        }
    }
    assert!(bare);

    let ra = cancel_tree(&mut a, GRACE).await;
    assert_eq!(ra.status, TerminalStatus::CleanupIncomplete, "{ra:?}");
    assert_eq!(ra.unattributed, vec![orphan]);
    assert!(!ra.subtree_verified);
    let rb = cancel_tree(&mut b, GRACE).await;
    assert_eq!(rb.status, TerminalStatus::CleanupIncomplete, "{rb:?}");
    assert!(alive(orphan), "ambiguous ownership: not signalled");

    // an execution that starts later cannot have started it
    let mut c = bash("exit 0");
    let rc = cancel_tree(&mut c, GRACE).await;
    assert_eq!(
        rc.status,
        TerminalStatus::VerifiedCleanWithinSession,
        "{rc:?}"
    );

    unsafe { libc::kill(orphan as i32, libc::SIGKILL) };
    for s in [&mut a, &mut b] {
        let r = cancel_tree(s, GRACE).await;
        assert_eq!(
            r.status,
            TerminalStatus::VerifiedCleanWithinSession,
            "{r:?}"
        );
    }
}
