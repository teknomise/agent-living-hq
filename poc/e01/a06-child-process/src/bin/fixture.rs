use std::io::{BufRead, Write};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "ok".to_string());

    if mode == "hold" {
        // Deterministic synchronisation: block until the parent sends a
        // line on stdin (or closes stdin), only then produce output.
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
    }

    let (stdout, stderr, code) = match mode.as_str() {
        "fail" => ("AGENT_HQ_CHILD_NONZERO", "AGENT_HQ_CHILD_EXPECTED_ERROR", 7),
        "ok" | "hold" => ("AGENT_HQ_CHILD_STDOUT_OK", "AGENT_HQ_CHILD_STDERR_OK", 0),
        _ => ("AGENT_HQ_CHILD_UNKNOWN_MODE", "AGENT_HQ_CHILD_EXPECTED_ERROR", 2),
    };

    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{stdout}");
    let _ = out.flush();
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{stderr}");
    let _ = err.flush();

    std::process::exit(code);
}
