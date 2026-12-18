use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

fn to_box<E: std::fmt::Display>(err: E) -> Box<dyn std::error::Error> {
    format!("{err}").into()
}
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const FIXTURE: &str = env!("CARGO_BIN_EXE_fixture");
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Debug)]
struct ReapOutcome {
    success: bool,
    code: u32,
    signal: Option<String>,
}

/// PTY master writer owned by a worker thread so every write is bounded
/// by a recv_timeout on the reply channel. A write blocked on a full PTY
/// input buffer is unblocked when the child dies and the slave side
/// closes (the write then fails with EIO), after which the worker sees
/// the closed job channel and exits; `shutdown` always joins it.
struct BoundedWriter {
    jobs: Option<Sender<(Vec<u8>, Sender<Result<(), String>>)>>,
    handle: Option<JoinHandle<()>>,
}

impl BoundedWriter {
    fn new(mut writer: Box<dyn Write + Send>) -> Self {
        let (tx, rx) = mpsc::channel::<(Vec<u8>, Sender<Result<(), String>>)>();
        let handle = std::thread::spawn(move || {
            while let Ok((bytes, reply)) = rx.recv() {
                let result = writer
                    .write_all(&bytes)
                    .and_then(|_| writer.flush())
                    .map_err(|err| err.to_string());
                let _ = reply.send(result);
            }
        });
        Self {
            jobs: Some(tx),
            handle: Some(handle),
        }
    }

    fn write_bounded(&self, bytes: &[u8], timeout: Duration) -> Result<(), String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.jobs
            .as_ref()
            .ok_or_else(|| "writer already shut down".to_string())?
            .send((bytes.to_vec(), reply_tx))
            .map_err(|_| "writer worker exited".to_string())?;
        match reply_rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err("bounded write timed out".to_string()),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err("writer worker exited".to_string())
            }
        }
    }

    /// Close the job channel and join the worker thread. Callers must
    /// have terminated the child first so a blocked write can surface
    /// EIO and the worker can finish; join therefore always returns.
    fn shutdown(mut self) -> bool {
        self.jobs.take();
        match self.handle.take() {
            Some(handle) => handle.join().is_ok(),
            None => false,
        }
    }
}

/// Deterministic release gate for the blocking-writer test double:
/// `write()` signals entry, then blocks until the test releases it.
struct ReleaseGate {
    released: Mutex<bool>,
    changed: Condvar,
}

impl ReleaseGate {
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
    fn is_released(&self) -> bool {
        *self.released.lock().unwrap()
    }
}

struct BlockingWriter {
    entered: Sender<()>,
    gate: Arc<ReleaseGate>,
}

impl Write for BlockingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = self.entered.send(());
        let mut released = self.gate.released.lock().unwrap();
        while !*released {
            released = self.gate.changed.wait(released).unwrap();
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn pty(rows: u16, cols: u16) -> portable_pty::PtyPair {
    native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty must succeed in the test environment")
}

fn start_reader(
    master: &dyn MasterPty,
) -> Result<(Receiver<Result<Vec<u8>, String>>, JoinHandle<()>), Box<dyn std::error::Error>> {
    let mut reader = master.try_clone_reader().map_err(to_box)?;
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    let handle = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break, // normal EOF
                Ok(n) => {
                    if tx.send(Ok(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(ref err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                // Linux PTY masters return EIO (os error 5) once the slave
                // side is closed and buffered output is drained. That is
                // the expected EOF condition for this reader. Every other
                // error is unexpected: forward it to the test thread as a
                // real failure instead of disguising it as termination.
                Err(ref err) if err.raw_os_error() == Some(5) => break,
                Err(err) => {
                    let _ = tx.send(Err(err.to_string()));
                    break;
                }
            }
        }
    });
    Ok((rx, handle))
}

/// Returns (needle found, unexpected reader error if one arrived).
fn wait_for_text(
    rx: &Receiver<Result<Vec<u8>, String>>,
    accumulated: &mut String,
    needle: &str,
    timeout: Duration,
) -> (bool, Option<String>) {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if accumulated.contains(needle) {
            return (true, None);
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return (accumulated.contains(needle), None);
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(chunk)) => accumulated.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(Err(err)) => return (accumulated.contains(needle), Some(err)),
            Err(_) => return (accumulated.contains(needle), None),
        }
    }
}

/// Drain any buffered unexpected-reader-error items (used on paths that
/// never wait for text, e.g. the hold/cleanup tests).
fn drain_reader_error(rx: &Receiver<Result<Vec<u8>, String>>) -> Option<String> {
    let mut unexpected = None;
    loop {
        match rx.try_recv() {
            Ok(Ok(_chunk)) => {}
            Ok(Err(err)) => {
                if unexpected.is_none() {
                    unexpected = Some(err);
                }
            }
            Err(_) => break,
        }
    }
    unexpected
}

/// Reap the child by bounded polling of `try_wait` on the calling thread
/// (no helper thread is spawned, so none can be left detached). When
/// `kill_first` is set the child is terminated through its owned handle
/// first; a kill error caused by the child having just exited is
/// arbitrated by the poll loop that follows — a genuine failure to reap
/// within `timeout` is returned as an error, never hidden.
fn reap_bounded(
    mut child: Box<dyn Child + Send + Sync>,
    kill_first: bool,
    timeout: Duration,
) -> Result<ReapOutcome, String> {
    if kill_first {
        let _ = child.kill();
    }
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(ReapOutcome {
                    success: status.success(),
                    code: status.exit_code(),
                    signal: status.signal().map(|s| s.to_string()),
                })
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    return Err("bounded reap timed out".to_string());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => return Err(err.to_string()),
        }
    }
}

fn observe_running(
    child: &mut Box<dyn Child + Send + Sync>,
) -> Result<bool, Box<dyn std::error::Error>> {
    // A just-spawned fixture is either already exited (Some) or still
    // running (None); one non-blocking poll is the deterministic check.
    Ok(child.try_wait()?.is_none())
}

#[test]
fn interactive_echo_over_pty() -> TestResult {
    let portable_pty::PtyPair { master, slave } = pty(24, 80);
    let mut cmd = CommandBuilder::new(FIXTURE);
    cmd.arg("echo");
    let child = slave.spawn_command(cmd).map_err(to_box)?;
    drop(slave); // parent copy of the slave fd; the child owns its ends
    let pid = child.process_id();

    let (rx, reader_handle) = match start_reader(master.as_ref()) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            return Err(err);
        }
    };
    let writer = match master.take_writer() {
        Ok(writer) => BoundedWriter::new(writer),
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            drop(master);
            let _ = reader_handle.join();
            return Err(format!("take_writer failed: {err:?}").into());
        }
    };

    let write_result = writer.write_bounded(b"AGENT_HQ_PTY_PING\n", Duration::from_secs(5));
    let mut accumulated = String::new();
    let (found, reader_error) = if write_result.is_ok() {
        wait_for_text(
            &rx,
            &mut accumulated,
            "AGENT_HQ_PTY_REPLY=AGENT_HQ_PTY_PING",
            Duration::from_secs(10),
        )
    } else {
        (false, None)
    };
    // On a failed/timed-out write the child may be blocked on input:
    // terminate it first so any blocked writer unblocks with EIO.
    let reap = reap_bounded(child, write_result.is_err(), Duration::from_secs(5));
    let _ = writer.shutdown();
    drop(master);
    let _ = reader_handle.join();
    let reader_error = reader_error.or_else(|| drain_reader_error(&rx));

    let pid = pid.expect("child must expose a pid");
    assert!(pid > 0);
    assert!(reader_error.is_none(), "unexpected PTY reader error: {reader_error:?}");
    write_result.expect("bounded write to the PTY master must succeed");
    assert!(found, "reply marker not received; output so far: {accumulated:?}");
    assert!(accumulated.contains("AGENT_HQ_PTY_REPLY=AGENT_HQ_PTY_PING"));
    let outcome = reap.expect("child must be waited and reaped within bound");
    assert!(outcome.success);
    assert_eq!(outcome.code, 0);
    Ok(())
}

#[test]
fn terminal_resize_seen_by_child() -> TestResult {
    // NOTE on evidence scope: this test proves the child *observes* the
    // resized terminal dimensions (120x40) when it queries them after the
    // parent's resize. It does not prove the child received or handled a
    // SIGWINCH signal; the fixture installs no signal handler.
    let portable_pty::PtyPair { master, slave } = pty(24, 80);
    let mut cmd = CommandBuilder::new(FIXTURE);
    cmd.arg("resize");
    let child = slave.spawn_command(cmd).map_err(to_box)?;
    drop(slave);
    let pid = child.process_id();

    let (rx, reader_handle) = match start_reader(master.as_ref()) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            return Err(err);
        }
    };
    let writer = match master.take_writer() {
        Ok(writer) => BoundedWriter::new(writer),
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            drop(master);
            let _ = reader_handle.join();
            return Err(format!("take_writer failed: {err:?}").into());
        }
    };

    let mut accumulated = String::new();
    let (ready, ready_reader_error) =
        wait_for_text(&rx, &mut accumulated, "AGENT_HQ_PTY_READY", Duration::from_secs(10));

    let resize_result = master
        .resize(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|err| err.to_string());
    let write_result = if resize_result.is_ok() {
        writer.write_bounded(b"query\n", Duration::from_secs(5))
    } else {
        Err("resize failed before query".to_string())
    };
    let (size_found, size_reader_error) = if write_result.is_ok() {
        wait_for_text(
            &rx,
            &mut accumulated,
            "AGENT_HQ_PTY_SIZE=120x40",
            Duration::from_secs(5),
        )
    } else {
        (false, None)
    };
    let kill_first = !(ready && resize_result.is_ok() && write_result.is_ok());
    let reap = reap_bounded(child, kill_first, Duration::from_secs(5));
    let _ = writer.shutdown();
    drop(master);
    let _ = reader_handle.join();
    let reader_error =
        ready_reader_error.or(size_reader_error).or_else(|| drain_reader_error(&rx));

    let pid = pid.expect("child must expose a pid");
    assert!(pid > 0);
    assert!(reader_error.is_none(), "unexpected PTY reader error: {reader_error:?}");
    assert!(ready, "fixture did not signal readiness; output: {accumulated:?}");
    resize_result.expect("PTY resize must succeed");
    write_result.expect("bounded query write must succeed");
    assert!(size_found, "resized dimensions not observed by child; output: {accumulated:?}");
    assert!(accumulated.contains("AGENT_HQ_PTY_SIZE=120x40"));
    let outcome = reap.expect("child must be waited and reaped within bound");
    assert!(outcome.success);
    assert_eq!(outcome.code, 0);
    Ok(())
}

#[test]
fn pty_hold_cleanup() -> TestResult {
    let portable_pty::PtyPair { master, slave } = pty(24, 80);
    let mut cmd = CommandBuilder::new(FIXTURE);
    cmd.arg("hold");
    let mut child = slave.spawn_command(cmd).map_err(to_box)?;
    drop(slave);
    let pid = child.process_id();

    let (rx, reader_handle) = match start_reader(master.as_ref()) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            return Err(err);
        }
    };
    let writer = match master.take_writer() {
        Ok(writer) => BoundedWriter::new(writer),
        Err(err) => {
            let _ = reap_bounded(child, true, Duration::from_secs(5));
            drop(master);
            let _ = reader_handle.join();
            return Err(format!("take_writer failed: {err:?}").into());
        }
    };

    let running = observe_running(&mut child);
    // Controlled timeout window: no release is ever sent, so the child
    // must remain alive for the whole window.
    let window = rx.recv_timeout(Duration::from_millis(300));
    let timed_out = matches!(window, Err(mpsc::RecvTimeoutError::Timeout));
    let still_running = matches!(child.try_wait(), Ok(None));

    // Terminate through the owned child handle, then reap (bounded).
    // Only after the child is dead is the writer shut down (its worker
    // can then finish any pending write with EIO) and joined.
    let reap = reap_bounded(child, true, Duration::from_secs(5));
    let _ = writer.shutdown();
    drop(master);
    let _ = reader_handle.join();
    let reader_error = drain_reader_error(&rx);

    let pid = pid.expect("child must expose a pid");
    assert!(pid > 0);
    assert!(reader_error.is_none(), "unexpected PTY reader error: {reader_error:?}");
    assert!(matches!(running, Ok(true)), "child was not observed running: {running:?}");
    assert!(timed_out, "expected the controlled timeout window to elapse with no output");
    assert!(still_running, "child must still be running after the timeout window");
    let outcome = reap.expect("terminated child must be waited and reaped within bound");
    assert!(!outcome.success, "killed child must not report success");
    assert!(outcome.signal.is_some(), "killed child must report a termination signal");
    Ok(())
}

#[test]
fn blocked_write_times_out_and_recovers() -> TestResult {
    // F01/F02/F03 (A07.2-R01): deterministic BoundedWriter verification
    // using a blocking test-double writer (std::sync only). The double
    // signals when write() is entered, then blocks on a Condvar until
    // the explicit release below — no sleep manufactures the block, and
    // the 5s caller timeout can therefore only fire while the
    // underlying write is genuinely still in progress.
    //
    // Preserved actual-PTY findings from A07.2 runs (do not overclaim):
    // a 64 KiB master write COMPLETED without blocking in both canonical
    // mode (line-reader fixture) and raw-park mode (no reader) on this
    // kernel, i.e. there is no evidence of PTY master-write
    // backpressure here. This test therefore proves the BoundedWriter
    // timeout/recovery lifecycle mechanics only; it does not prove that
    // terminating a child unblocks a real PTY writer.
    let gate = Arc::new(ReleaseGate {
        released: Mutex::new(false),
        changed: Condvar::new(),
    });
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let double = BlockingWriter {
        entered: entered_tx,
        gate: Arc::clone(&gate),
    };
    let writer = BoundedWriter::new(Box::new(double));

    let payload = vec![b'A'; 64 * 1024];
    let started = std::time::Instant::now();
    let write_result = writer.write_bounded(&payload, Duration::from_secs(5));
    let elapsed = started.elapsed();
    let write_timed_out =
        matches!(&write_result, Err(msg) if msg.contains("bounded write timed out"));

    // The worker entered write() (signalled before blocking) and the
    // gate is still unreleased at this point, so the underlying write
    // provably had not completed when the timeout was returned.
    let entered_write = entered_rx.try_recv().is_ok();
    let released_before_timeout = gate.is_released();

    // Explicit release: the blocked write now completes normally.
    gate.release();
    // Shutdown closes the job channel and joins the worker thread.
    let joined = writer.shutdown();

    assert!(write_timed_out, "blocked write must time out at 5s, got: {write_result:?}");
    assert!(
        elapsed >= Duration::from_secs(4),
        "timeout must elapse (approx. 5s), elapsed was {elapsed:?}"
    );
    assert!(entered_write, "test double must have entered write() before blocking");
    assert!(!released_before_timeout, "underlying write must not complete before release");
    assert!(joined, "BoundedWriter worker must be joined by shutdown()");
    Ok(())
}
