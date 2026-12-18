use portable_pty::MasterPty;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tokio::process::Child;
use tokio::task::JoinHandle;

/// Concurrent stdout/stderr drains for a tokio child. EOF is observed
/// only when a drain completes by reaching end-of-file; aborting a
/// drain after a timeout reports joined=true but eof=false honestly.
pub struct TokioIo {
    stdout_task: Option<JoinHandle<io::Result<Vec<u8>>>>,
    stderr_task: Option<JoinHandle<io::Result<Vec<u8>>>>,
    pub stdout: Option<Vec<u8>>,
    pub stderr: Option<Vec<u8>>,
}

impl TokioIo {
    pub fn take_from_child(child: &mut Child) -> Self {
        use tokio::io::AsyncReadExt;
        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stdout_pipe.take() {
                pipe.read_to_end(&mut buf).await?;
            }
            Ok(buf)
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stderr_pipe.take() {
                pipe.read_to_end(&mut buf).await?;
            }
            Ok(buf)
        });
        Self {
            stdout_task: Some(stdout_task),
            stderr_task: Some(stderr_task),
            stdout: None,
            stderr: None,
        }
    }

    pub fn tasks_finished(&self) -> bool {
        let out_done = self.stdout_task.as_ref().map_or(true, |t| t.is_finished());
        let err_done = self.stderr_task.as_ref().map_or(true, |t| t.is_finished());
        out_done && err_done
    }

    /// Wait (bounded) for both drains to reach EOF. Resumable: on
    /// timeout the tasks are left running untouched and (false, false)
    /// is returned, so a later finish() after external events (e.g. an
    /// escaped descendant finally dying) can still observe the real EOF.
    pub async fn finish(&mut self, timeout: Duration) -> (bool, bool) {
        if self.stdout.is_some() && self.stderr.is_some() {
            return (true, true);
        }
        let mut out_task = self.stdout_task.take();
        let mut err_task = self.stderr_task.take();
        let joined = match (out_task.as_mut(), err_task.as_mut()) {
            (Some(out), Some(err)) => {
                match tokio::time::timeout(timeout, async { tokio::join!(&mut *out, &mut *err) }).await {
                    Ok((out_res, err_res)) => {
                        if let Ok(Ok(bytes)) = out_res {
                            self.stdout = Some(bytes);
                        }
                        if let Ok(Ok(bytes)) = err_res {
                            self.stderr = Some(bytes);
                        }
                        true
                    }
                    Err(_) => false,
                }
            }
            _ => true,
        };
        if !joined {
            self.stdout_task = out_task;
            self.stderr_task = err_task;
            return (false, false);
        }
        let eof = self.stdout.is_some() && self.stderr.is_some();
        (eof, true)
    }

    /// Abort any still-running drains and await them: joined=true,
    /// eof only if both already completed.
    pub async fn stop(&mut self) -> (bool, bool) {
        if let Some(mut task) = self.stdout_task.take() {
            task.abort();
            let _ = (&mut task).await;
        }
        if let Some(mut task) = self.stderr_task.take() {
            task.abort();
            let _ = (&mut task).await;
        }
        let eof = self.stdout.is_some() && self.stderr.is_some();
        (eof, true)
    }

    pub fn stdout_text(&self) -> String {
        self.stdout
            .as_ref()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default()
    }

    pub fn stderr_text(&self) -> String {
        self.stderr
            .as_ref()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default()
    }
}

/// PTY master writer on a worker thread with a bounded reply wait,
/// identical in lifecycle to the A07-tested pattern: join is explicit
/// via `shutdown() -> bool`, and a blocked write can only be freed by
/// the slave side closing (observed EOF/EIO), after which the worker
/// sees the closed job channel and exits.
pub struct BoundedWriter {
    jobs: Option<mpsc::Sender<(Vec<u8>, mpsc::Sender<Result<(), String>>)>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl BoundedWriter {
    pub fn new(mut writer: Box<dyn Write + Send>) -> Self {
        let (tx, rx) = mpsc::channel::<(Vec<u8>, mpsc::Sender<Result<(), String>>)>();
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

    pub fn write_bounded(&self, bytes: &[u8], timeout: Duration) -> Result<(), String> {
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

    pub fn shutdown(mut self) -> bool {
        self.jobs.take();
        match self.handle.take() {
            Some(handle) => handle.join().is_ok(),
            None => false,
        }
    }
}

/// PTY IO workers: a polling reader on a dup'd master fd (never a
/// potentially endless blocking read) plus the BoundedWriter above.
/// The reader can always be stopped via the cancellation flag (checked
/// every poll cycle, <=100ms) and is joined explicitly in `finish`.
pub struct PtyIo {
    reader_rx: mpsc::Receiver<Result<Vec<u8>, String>>,
    reader_handle: Option<std::thread::JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
    writer: Option<BoundedWriter>,
    pub output: String,
    pub reader_error: Option<String>,
    reader_natural_eof: bool,
}

impl PtyIo {
    pub fn start(master: &dyn MasterPty) -> io::Result<Self> {
        let master_fd = master
            .as_raw_fd()
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "PTY master has no fd"))?;
        // SAFETY: dup gives this thread its own owned descriptor referring
        // to the same PTY master; it is closed when the thread exits.
        let dup_fd = unsafe { libc::dup(master_fd) };
        if dup_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let writer = BoundedWriter::new(
            master
                .take_writer()
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("{err:?}")))?,
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
        let thread_cancel = Arc::clone(&cancel);
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            'outer: loop {
                if thread_cancel.load(Ordering::SeqCst) {
                    break;
                }
                let mut pfd = libc::pollfd {
                    fd: dup_fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: pfd and dup_fd are valid for this call; the fd
                // is owned by this thread for the whole loop.
                let rc = unsafe { libc::poll(&mut pfd, 1, 100) };
                if rc < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    let _ = tx.send(Err(err.to_string()));
                    break;
                }
                if rc == 0 {
                    continue;
                }
                if pfd.revents & libc::POLLIN != 0 {
                    // SAFETY: buf is a valid writable slice for the read.
                    let n = unsafe {
                        libc::read(
                            dup_fd,
                            buf.as_mut_ptr() as *mut libc::c_void,
                            buf.len(),
                        )
                    };
                    if n > 0 {
                        if tx.send(Ok(buf[..n as usize].to_vec())).is_err() {
                            break 'outer;
                        }
                        continue;
                    } else if n == 0 {
                        break; // EOF
                    } else {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        if err.raw_os_error() == Some(5) {
                            break; // Linux PTY EIO after slave closure: expected EOF
                        }
                        let _ = tx.send(Err(err.to_string()));
                        break;
                    }
                }
                if pfd.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                    // Drain-or-EOF final attempt, then stop. POLLHUP with
                    // buffered data may still carry a final readable chunk.
                    let n = unsafe {
                        libc::read(
                            dup_fd,
                            buf.as_mut_ptr() as *mut libc::c_void,
                            buf.len(),
                        )
                    };
                    if n > 0 {
                        if tx.send(Ok(buf[..n as usize].to_vec())).is_err() {
                            break 'outer;
                        }
                        continue;
                    }
                    break;
                }
            }
            // SAFETY: dup_fd is owned by this thread and closed once here.
            unsafe {
                libc::close(dup_fd);
            }
        });
        Ok(Self {
            reader_rx: rx,
            reader_handle: Some(handle),
            cancel,
            writer: Some(writer),
            output: String::new(),
            reader_error: None,
            reader_natural_eof: false,
        })
    }

    pub fn write_bounded(&self, bytes: &[u8], timeout: Duration) -> Result<(), String> {
        match self.writer.as_ref() {
            Some(writer) => writer.write_bounded(bytes, timeout),
            None => Err("pty writer already shut down".to_string()),
        }
    }

    /// Non-blocking drain of already-received chunks into `output`
    /// (and recording of any unexpected reader error).
    pub fn drain_output(&mut self) {
        loop {
            match self.reader_rx.try_recv() {
                Ok(Ok(chunk)) => self.output.push_str(&String::from_utf8_lossy(&chunk)),
                Ok(Err(err)) => {
                    if self.reader_error.is_none() {
                        self.reader_error = Some(err);
                    }
                }
                Err(_) => break,
            }
        }
    }

    /// Wait (bounded) for the reader to finish on its own via slave
    /// closure (EOF/EIO). Resumable: on timeout nothing is stopped and
    /// (false, false) is returned; call `finish` again after external
    /// events, or `stop` to force-join the workers.
    pub async fn finish(&mut self, timeout: Duration) -> (bool, bool) {
        if self.reader_handle.is_none() {
            return (self.reader_natural_eof, self.writer.is_none());
        }
        let deadline = std::time::Instant::now() + timeout;
        let eof_observed = loop {
            self.drain_output();
            let finished = self
                .reader_handle
                .as_ref()
                .map_or(true, |h| h.is_finished());
            if finished {
                break true;
            }
            if std::time::Instant::now() >= deadline {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if !eof_observed {
            return (false, false);
        }
        self.reader_natural_eof = true;
        let writer_joined = match self.writer.take() {
            Some(writer) => writer.shutdown(),
            None => true,
        };
        let reader_joined = match self.reader_handle.take() {
            Some(handle) => handle.join().is_ok(),
            None => true,
        };
        self.drain_output();
        (true, writer_joined && reader_joined)
    }

    /// Stop the workers: cancel flag + writer shutdown + reader join.
    /// EOF is credited only if the reader had already finished naturally.
    pub fn stop(&mut self) -> (bool, bool) {
        let natural = self
            .reader_handle
            .as_ref()
            .map_or(self.reader_natural_eof, |h| h.is_finished());
        self.cancel.store(true, Ordering::SeqCst);
        let writer_joined = match self.writer.take() {
            Some(writer) => writer.shutdown(),
            None => true,
        };
        let reader_joined = match self.reader_handle.take() {
            Some(handle) => handle.join().is_ok(),
            None => true,
        };
        self.drain_output();
        (natural, writer_joined && reader_joined)
    }
}
