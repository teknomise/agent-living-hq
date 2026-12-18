use agent_hq_a06_poc::{collect, ensure_reaped, spawn_directed};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;

const FIXTURE: &str = env!("CARGO_BIN_EXE_fixture");
type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Bounded observation of the running state via the owned child handle.
/// Returns Ok(true) once `try_wait` reports the child is still running.
async fn observe_running(child: &mut Child, timeout: Duration) -> std::io::Result<bool> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_none() {
            return Ok(true);
        }
        if std::time::Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn no_pid() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, "child has no pid")
}

#[tokio::test]
async fn successful_child_lifecycle() -> TestResult {
    // Spawn the held fixture: it cannot exit until a line arrives on stdin,
    // so a running observation below is deterministic, not sleep-based.
    let mut child = spawn_directed(FIXTURE, &["hold"])?;
    let pid = child.id().ok_or_else(no_pid)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "child stdin missing"))?;

    let running = observe_running(&mut child, Duration::from_secs(5)).await;
    let wrote = tokio::time::timeout(Duration::from_secs(5), stdin.write_all(b"release\n")).await;
    drop(stdin);

    let outcome = match (running, wrote) {
        (Ok(true), Ok(Ok(()))) => collect(&mut child).await?,
        (running, wrote) => {
            let _ = ensure_reaped(&mut child).await;
            return Err(
                format!("held fixture did not reach release: running={running:?} wrote={wrote:?}")
                    .into(),
            );
        }
    };
    // Reap is explicit and idempotent to confirm after collection.
    let reaped = ensure_reaped(&mut child).await?;

    assert_eq!(outcome.pid, pid);
    assert!(pid > 0);
    assert_eq!(outcome.stdout, "AGENT_HQ_CHILD_STDOUT_OK\n");
    assert_eq!(outcome.stderr, "AGENT_HQ_CHILD_STDERR_OK\n");
    assert_eq!(outcome.status.code(), Some(0));
    assert!(outcome.status.success());
    assert_eq!(reaped.code(), Some(0));
    Ok(())
}

#[tokio::test]
async fn nonzero_child_lifecycle() -> TestResult {
    let mut child = spawn_directed(FIXTURE, &["fail"])?;
    let pid = child.id().ok_or_else(no_pid)?;

    // collect() waits (bounded) and reaps before any assertion runs.
    let outcome = collect(&mut child).await?;
    let reaped = ensure_reaped(&mut child).await?;

    assert_eq!(outcome.pid, pid);
    assert_eq!(outcome.stdout, "AGENT_HQ_CHILD_NONZERO\n");
    assert_eq!(outcome.stderr, "AGENT_HQ_CHILD_EXPECTED_ERROR\n");
    assert_eq!(outcome.status.code(), Some(7));
    assert!(!outcome.status.success());
    assert_eq!(reaped.code(), Some(7));
    Ok(())
}

#[tokio::test]
async fn failed_path_cleanup() -> TestResult {
    // Spawn the held fixture and never release it. The stdin handle is
    // taken out of the child and kept open for the whole test: tokio's
    // Child::wait() would otherwise close the still-owned stdin, which
    // would look like EOF to the fixture and let it exit on its own
    // instead of demonstrating a real timeout.
    let mut child = spawn_directed(FIXTURE, &["hold"])?;
    let pid = child.id().ok_or_else(no_pid)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "child stdin missing"))?;

    let running = observe_running(&mut child, Duration::from_secs(5)).await;
    if !matches!(running, Ok(true)) {
        let _ = ensure_reaped(&mut child).await;
        drop(stdin);
        return Err(format!("held fixture was not observed running: {running:?}").into());
    }

    // Controlled timeout on waiting for a process that cannot finish
    // while its stdin stays open and no release line is sent.
    let timed_out = tokio::time::timeout(Duration::from_millis(300), child.wait()).await;
    // After the timeout the child must still be running (not exited,
    // not accidentally released via a closed stdin).
    let still_running = matches!(child.try_wait(), Ok(None));

    // Cleanup of the direct child only, through the owned handle:
    // terminate, then wait to reap. Stdin is released only afterwards.
    let status = ensure_reaped(&mut child).await;
    drop(stdin);
    let status = status?;

    assert!(pid > 0);
    assert!(timed_out.is_err(), "wait on held fixture must time out");
    assert!(still_running, "child must still be running after the timeout");
    assert!(!status.success());
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(9), "cleanup must terminate via SIGKILL");
    }
    Ok(())
}
