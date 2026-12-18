use agent_hq_a09_poc::procfs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

/// Trusted launcher: optionally joins the assigned execution cgroup
/// (self-placement before any workload exists), records readiness,
/// then either parks itself (launcher-only mode) or execs the fixture
/// workload in-place (same pid). It never runs the workload before the
/// membership write has been attempted and verified by readback.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ready_dir = PathBuf::from(args.get(1).cloned().unwrap_or_default());
    let _ = std::fs::create_dir_all(&ready_dir);
    let pid = std::process::id();
    let starttime = procfs::read_stat(pid).map(|i| i.starttime).unwrap_or(0);

    let cgroup = std::env::var("LAUNCHER_CGROUP").unwrap_or_default();
    let mut joined = false;
    if !cgroup.is_empty() {
        let procs = format!("{cgroup}/cgroup.procs");
        if std::fs::write(&procs, format!("{pid}\n")).is_ok() {
            if let Ok(text) = std::fs::read_to_string(&procs) {
                joined = text.lines().any(|line| line.trim() == pid.to_string());
            }
        }
    }

    let ready_content = format!(
        "launcher pid={pid} starttime={starttime} joined={joined}\n"
    );
    let launcher_ready = ready_dir.join("launcher.ready");
    if let Ok(mut file) = std::fs::File::create(&launcher_ready) {
        let _ = file.write_all(ready_content.as_bytes());
        let _ = file.flush();
        let _ = file.sync_all();
    }

    let exec_workload = std::env::var("LAUNCHER_EXEC_WORKLOAD").map(|v| v == "1").unwrap_or(false);
    if exec_workload {
        // Two-stage permission barrier (used in both Option A and
        // launcher_exec Option B): (1) wait for the Executor's go-file
        // (written only after EXEC_PERMITTED is durable), signal
        // receipt via go-seen, then (2) wait for the separate exec-go
        // file before exec-ing. The gap between go-seen and exec-go is
        // a deterministic barrier the crash tests rely on: the launcher
        // provably has not exec'd while parked between the two files.
        let go_path = ready_dir.join("launcher.go");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !go_path.exists() {
            if std::time::Instant::now() >= deadline {
                eprintln!("launcher go-file timed out");
                std::process::exit(3);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        {
            let seen_path = ready_dir.join("launcher.go-seen");
            if let Ok(mut file) = std::fs::File::create(&seen_path) {
                let _ = file.write_all(b"seen\n");
                let _ = file.flush();
                let _ = file.sync_all();
            }
        }
        let exec_go_path = ready_dir.join("launcher.exec-go");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !exec_go_path.exists() {
            if std::time::Instant::now() >= deadline {
                eprintln!("launcher exec-go timed out");
                std::process::exit(3);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Post-exec-go barrier (T35): signal that exec-go was consumed,
        // then park until the separate release-exec file appears. The
        // Executor writes release only after observing this signal, so
        // a crash injected here provably leaves the workload un-exec'd.
        {
            let seen_path = ready_dir.join("launcher.exec-go-seen");
            if let Ok(mut file) = std::fs::File::create(&seen_path) {
                let _ = file.write_all(b"seen\n");
                let _ = file.flush();
                let _ = file.sync_all();
            }
        }
        let release_path = ready_dir.join("launcher.release-exec");
        // Generous bound: the crash tests hold this barrier across an
        // Executor restart + recovery assertions before releasing it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !release_path.exists() {
            if std::time::Instant::now() >= deadline {
                eprintln!("launcher release-exec timed out");
                std::process::exit(3);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Privilege drop for the workload, if a distinct workload uid is
        // configured. Failure here is fatal (never exec with the
        // cgroup-admin uid retained).
        if let Ok(wuid_text) = std::env::var("LAUNCHER_WORKLOAD_UID") {
            if let Ok(wuid) = wuid_text.parse::<u32>() {
                if wuid != unsafe { libc::geteuid() } {
                    let gid = std::env::var("LAUNCHER_WORKLOAD_GID")
                        .ok()
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(wuid);
                    let rc_g = unsafe { libc::setgid(gid) };
                    let rc_u = if rc_g == 0 { unsafe { libc::setuid(wuid) } } else { -1 };
                    if rc_u != 0 {
                        eprintln!("launcher privilege drop to uid {wuid} failed");
                        std::process::exit(3);
                    }
                }
            }
        }
        let workload_bin = std::env::var("LAUNCHER_WORKLOAD_BIN").unwrap_or_default();
        let workload_mode = std::env::var("LAUNCHER_WORKLOAD_MODE").unwrap_or_else(|_| "park".to_string());
        let mut cmd = Command::new(&workload_bin);
        cmd.arg(&workload_mode).arg(&ready_dir);
        let err = cmd.exec();
        eprintln!("launcher exec failed: {err}");
        std::process::exit(3);
    }

    loop {
        std::thread::park();
    }
}
