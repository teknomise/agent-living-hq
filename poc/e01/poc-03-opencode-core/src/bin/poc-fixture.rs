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
    let mode = std::env::args().nth(1).unwrap_or_else(|| "echo".to_string());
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
        other => {
            out_line(&format!("FIXTURE_UNKNOWN_MODE:{other}"));
            std::process::exit(2);
        }
    }
}
