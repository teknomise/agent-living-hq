use portable_pty::{native_pty_system, CommandBuilder, PtyPair, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::Duration;

fn to_box<E: std::fmt::Display>(err: E) -> Box<dyn std::error::Error> {
    format!("{err}").into()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = std::env::current_exe()?
        .parent()
        .expect("binary path has a parent directory")
        .join("fixture");

    let PtyPair { master, slave } = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(to_box)?;
    let mut cmd = CommandBuilder::new(fixture);
    cmd.arg("echo");
    let mut child = slave.spawn_command(cmd).map_err(to_box)?;
    drop(slave); // parent copy of the slave fd; the child owns its ends
    let pid = child.process_id();

    let mut reader = master.try_clone_reader().map_err(to_box)?;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reader_handle = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(ref err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                // Linux PTY master: EIO (os error 5) once the slave side
                // is closed and drained — the expected EOF here. Any
                // other error also ends this demo reader.
                Err(_) => break,
            }
        }
    });

    // Bounded write on a worker thread; on timeout the child is killed
    // first so the blocked write surfaces EIO and the worker can finish.
    let mut writer = master.take_writer().map_err(to_box)?;
    let (job_tx, job_rx) = mpsc::channel::<Vec<u8>>();
    let (done_tx, done_rx) = mpsc::channel::<Result<(), String>>();
    let writer_done = done_tx.clone();
    let writer_handle = std::thread::spawn(move || {
        while let Ok(bytes) = job_rx.recv() {
            let result = writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .map_err(|err| err.to_string());
            let stop = result.is_err();
            let _ = writer_done.send(result);
            if stop {
                break;
            }
        }
    });
    let _ = job_tx.send(b"AGENT_HQ_PTY_PING\n".to_vec());
    drop(job_tx);
    match done_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(err.into()),
        Err(_) => {
            let _ = child.kill();
            let _ = writer_handle.join();
            return Err("bounded PTY write timed out".into());
        }
    }

    let mut accumulated = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !accumulated.contains("AGENT_HQ_PTY_REPLY=AGENT_HQ_PTY_PING") {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok(chunk) => accumulated.push_str(&String::from_utf8_lossy(&chunk)),
            Err(_) => break,
        }
    }

    let status = child.wait()?;
    let _ = writer_handle.join();
    drop(master);
    let _ = reader_handle.join();
    println!("pid={pid:?}");
    println!("exit_success={}", status.success());
    print!("pty_output={accumulated}");
    Ok(())
}
