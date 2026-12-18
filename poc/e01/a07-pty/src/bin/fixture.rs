use std::io::{self, BufRead, Write};
use std::process::{Command, Stdio};

fn print_marker(stdout: &str, stderr: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{stdout}");
    let _ = out.flush();
    let mut err = io::stderr().lock();
    let _ = writeln!(err, "{stderr}");
    let _ = err.flush();
}

fn read_line() -> String {
    let mut line = String::new();
    let _ = io::stdin().lock().read_line(&mut line);
    line
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "echo".to_string());

    match mode.as_str() {
        "echo" => {
            let line = read_line();
            let reply = format!("AGENT_HQ_PTY_REPLY={}", line.trim_end_matches(['\r', '\n']));
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
            std::process::exit(0);
        }
        "resize" => {
            // Signal readiness, wait for the parent's query line, then
            // report the size the child itself observes via stty(1)
            // (which ioctls its stdin, here the PTY slave).
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "AGENT_HQ_PTY_READY");
            let _ = out.flush();
            drop(out);
            let _ = read_line();
            match Command::new("stty")
                .arg("size")
                .stdin(Stdio::inherit())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
            {
                Ok(output) => {
                    let text = String::from_utf8_lossy(&output.stdout);
                    let mut parts = text.split_whitespace();
                    let rows = parts.next().unwrap_or("?");
                    let cols = parts.next().unwrap_or("?");
                    let mut out = io::stdout().lock();
                    let _ = writeln!(out, "AGENT_HQ_PTY_SIZE={cols}x{rows}");
                    let _ = out.flush();
                    std::process::exit(0);
                }
                Err(_) => {
                    let mut err = io::stderr().lock();
                    let _ = writeln!(err, "AGENT_HQ_PTY_STTY_FAILED");
                    let _ = err.flush();
                    std::process::exit(2);
                }
            }
        }
        "hold" => {
            // Switch stdin to raw mode, then park without ever reading.
            // A parent write therefore fills the raw PTY input queue and
            // blocks (instead of being drained by a canonical-mode line
            // reader), which is exactly the blocked-write condition the
            // timeout test needs. The process ends only when the parent
            // terminates it through its owned handle.
            let _ = Command::new("stty")
                .arg("raw")
                .arg("-echo")
                .stdin(Stdio::inherit())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            loop {
                std::thread::park();
            }
        }
        _ => {
            print_marker("AGENT_HQ_PTY_UNKNOWN_MODE", "AGENT_HQ_PTY_UNKNOWN_MODE");
            std::process::exit(2);
        }
    }
}
