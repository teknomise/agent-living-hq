use agent_hq_a08_poc::cancellation::cancel_tree;
use agent_hq_a08_poc::session::OwnedSession;
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = std::env::current_exe()?
        .parent()
        .expect("binary path has a parent directory")
        .join("fixture");
    let ready_dir = std::env::temp_dir().join("agent-hq-a08-demo");
    std::fs::create_dir_all(&ready_dir)?;

    let mut session = OwnedSession::spawn_tokio(&fixture, &["tree1", ready_dir.to_str().expect("utf8 path")])?;
    println!(
        "root_pid={} pgid={} sid={} starttime={}",
        session.root_pid, session.pgid, session.sid, session.root_starttime
    );

    // Bounded wait for the root ready-file (tree fully spawned).
    let ready = ready_dir.join("root.ready");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !ready.exists() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let report = cancel_tree(&mut session, Duration::from_secs(2)).await;
    println!(
        "status={:?} direct_reaped={} session_empty={} io_end={} io_joined={}",
        report.status,
        report.direct_child_reaped,
        report.session_empty,
        report.io_end_observed,
        report.io_workers_joined
    );
    Ok(())
}
