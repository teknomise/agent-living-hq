use std::ffi::OsStr;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

const COLLECT_TIMEOUT: Duration = Duration::from_secs(10);
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ChildOutcome {
    pub pid: u32,
    pub status: std::process::ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Spawn an explicit executable with explicit arguments. No shell is
/// involved. stdin/stdout/stderr are piped; `kill_on_drop(true)` is only
/// a fallback safety net — callers still terminate and reap explicitly
/// through the borrowed child handle.
pub fn spawn_directed<S: AsRef<OsStr>>(exe: S, args: &[&str]) -> std::io::Result<Child> {
    Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
}

fn timed_out(what: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!("{what} exceeded its time bound"),
    )
}

/// Wait for the child to exit (bounded), draining stdout and stderr
/// concurrently, and return its actual exit status with both streams
/// captured separately. The child handle is borrowed throughout, so
/// ownership is retained: on timeout or error the child is explicitly
/// terminated and reaped (bounded) before this returns, and that
/// failure is reported as an error — never as success.
pub async fn collect(child: &mut Child) -> std::io::Result<ChildOutcome> {
    let pid = child
        .id()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "child has no pid"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let mut stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            pipe.read_to_end(&mut buf).await?;
        }
        Ok::<Vec<u8>, std::io::Error>(buf)
    });
    let mut stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe.take() {
            pipe.read_to_end(&mut buf).await?;
        }
        Ok::<Vec<u8>, std::io::Error>(buf)
    });

    let status = match tokio::time::timeout(COLLECT_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(err)) => {
            // Wait failed: still attempt a bounded reap, surface the
            // original error, and stop the reader tasks.
            let _ = tokio::time::timeout(CLEANUP_TIMEOUT, ensure_reaped(child)).await;
            stdout_task.abort();
            stderr_task.abort();
            return Err(err);
        }
        Err(_) => {
            // Collection timed out: explicitly terminate and reap the
            // still-owned child within the cleanup bound, then report
            // the timeout (or the reap failure) as an error.
            stdout_task.abort();
            stderr_task.abort();
            match tokio::time::timeout(CLEANUP_TIMEOUT, ensure_reaped(child)).await {
                Ok(Ok(_status)) => return Err(timed_out("output collection")),
                Ok(Err(err)) => return Err(err),
                Err(_) => return Err(timed_out("cleanup reap")),
            }
        }
    };

    // The child has exited and been reaped by wait(); both pipes reach
    // EOF, so the concurrent readers finish. Bound this join as well.
    let stdout = match tokio::time::timeout(CLEANUP_TIMEOUT, &mut stdout_task).await {
        Ok(Ok(Ok(bytes))) => bytes,
        Ok(Ok(Err(err))) => return Err(err),
        Ok(Err(join_err)) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("stdout reader failed: {join_err}"),
            ))
        }
        Err(_) => {
            stdout_task.abort();
            stderr_task.abort();
            return Err(timed_out("stdout collection"));
        }
    };
    let stderr = match tokio::time::timeout(CLEANUP_TIMEOUT, &mut stderr_task).await {
        Ok(Ok(Ok(bytes))) => bytes,
        Ok(Ok(Err(err))) => return Err(err),
        Ok(Err(join_err)) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("stderr reader failed: {join_err}"),
            ))
        }
        Err(_) => {
            stderr_task.abort();
            return Err(timed_out("stderr collection"));
        }
    };

    Ok(ChildOutcome {
        pid,
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// Reap the child, terminating it first if it is still running. The
/// cleanup wait is bounded; a kill-signalling race against natural
/// exit is arbitrated by the wait, whose result (or error) is returned
/// rather than swallowed.
pub async fn ensure_reaped(child: &mut Child) -> std::io::Result<std::process::ExitStatus> {
    if let Some(status) = child.try_wait()? {
        return Ok(status);
    }
    let _ = child.start_kill();
    match tokio::time::timeout(CLEANUP_TIMEOUT, child.wait()).await {
        Ok(result) => result,
        Err(_) => Err(timed_out("cleanup wait")),
    }
}
