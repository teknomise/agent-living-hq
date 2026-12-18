//! Synthetic POC01.1 fixture workload (no OpenCode, no provider).
//!
//! Modes (argv[1]):
//! - `echo`: line-echo loop. Prints `FIXTURE_READY echo`, echoes each
//!   stdin line as `ECHO:<line>`, exits 0 printing `BYE` on line `exit`.
//! - `hold`: prints `READY`, waits for stdin line `release`, prints
//!   `RELEASED` and exits 0. Other lines are echoed as `SAW:<line>`.
//! - `descendant`: spawns `sleep 300` in the same session, prints
//!   `DESCENDANT_PID:<pid>` and `READY`, then parks forever (only tree
//!   cancellation terminates it).
//! - `sleep`: prints `READY`, then sleeps (park loop).
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

fn out_line(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{s}");
    let _ = out.flush();
}

fn main() {
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "echo".to_string());
    match mode.as_str() {
        "echo" => {
            out_line("FIXTURE_READY echo");
            let stdin = std::io::stdin();
            let mut lines = stdin.lock().lines();
            while let Some(Ok(line)) = lines.next() {
                let trimmed = line.trim();
                if trimmed == "exit" {
                    out_line("BYE");
                    std::process::exit(0);
                }
                out_line(&format!("ECHO:{trimmed}"));
            }
            std::process::exit(0);
        }
        "hold" => {
            out_line("READY");
            let stdin = std::io::stdin();
            let mut lines = stdin.lock().lines();
            while let Some(Ok(line)) = lines.next() {
                let trimmed = line.trim();
                if trimmed == "release" {
                    out_line("RELEASED");
                    std::process::exit(0);
                }
                out_line(&format!("SAW:{trimmed}"));
            }
            std::process::exit(0);
        }
        "descendant" => {
            match Command::new("sleep")
                .arg("300")
                .stdin(Stdio::inherit())
                .spawn()
            {
                Ok(child) => out_line(&format!("DESCENDANT_PID:{}", child.id())),
                Err(err) => out_line(&format!("DESCENDANT_SPAWN_FAILED:{err}")),
            }
            out_line("READY");
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        "sleep" => {
            out_line("READY");
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        "ticker" => {
            // POC07: autonomous event source (keeps spooling while the
            // CP is down, for restart/replay tests).
            out_line("READY");
            let mut n = 0u64;
            loop {
                n += 1;
                out_line(&format!("TICK:{n}"));
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        "silent" => {
            // POC07.2 T16: no stdout output at all; read one line and
            // exit 0 silently, so the event stream is exactly
            // EXECUTING (seq 1) -> COMPLETED (seq 2). Echo is disabled
            // first (otherwise the PTY line discipline echoes the
            // input back as a pty.output chunk), then a ready file
            // (argv[2]) signals the test that echo is already off.
            let _ = Command::new("stty")
                .arg("-echo")
                .stdin(std::process::Stdio::inherit())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if let Some(ready_path) = std::env::args().nth(2) {
                let _ = std::fs::write(&ready_path, "ready");
            }
            let stdin = std::io::stdin();
            let mut lines = stdin.lock().lines();
            let _ = lines.next();
            std::process::exit(0);
        }
        "ticker-fast" => {
            // POC07 T08: rapid autonomous events for bounded-queue
            // overflow determinism (tight try_send loop vs 1-slot queue).
            out_line("READY");
            let mut n = 0u64;
            let padding = "x".repeat(2000);
            loop {
                n += 1;
                out_line(&format!("TICK:{n}:{padding}"));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        other => {
            out_line(&format!("FIXTURE_UNKNOWN_MODE:{other}"));
            std::process::exit(2);
        }
    }
}
