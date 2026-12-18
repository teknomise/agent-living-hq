use agent_hq_a09_poc::framing::{read_frame, write_frame};
use agent_hq_a09_poc::identity;
use serde_json::Value;
use std::time::Duration;
use tokio::net::UnixStream;

/// Minimal Control Plane client used by the restart test: announces its
/// kernel identity (pid/starttime/cgroup) to a ready file, waits for the
/// harness to register that identity, connects, forwards exactly one
/// request read from a file, writes the response to a file, then holds
/// the connection open until killed.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("probe-connect") {
        // Permission-layer probe only: attempt the kernel connect and
        // report the outcome. No protocol frame is sent.
        let path = args.get(2).expect("probe-connect needs a socket path");
        match std::os::unix::net::UnixStream::connect(path) {
            Ok(_) => {
                println!("CONNECT_OK");
                return Ok(());
            }
            Err(err) => {
                println!("CONNECT_ERR {err}");
                std::process::exit(1);
            }
        }
    }
    let socket = args.get(1).expect("socket path");
    let ready_path = args.get(2).expect("ready path");
    let go_path = args.get(3).expect("go path");
    let request_path = args.get(4).expect("request path");
    let response_path = args.get(5).expect("response path");

    let pid = std::process::id();
    let starttime = identity::current_starttime();
    let cgroup = identity::current_cgroup_path();
    std::fs::write(
        ready_path,
        format!("pid={pid}\nstarttime={starttime}\ncgroup={cgroup}\nuid={}\n", identity::current_uid()),
    )?;

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !std::path::Path::new(go_path).exists() {
        if std::time::Instant::now() >= deadline {
            return Err("timed out waiting for go signal".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let mut stream = UnixStream::connect(socket).await?;
    let request_text = std::fs::read_to_string(request_path)?;
    let request: Value = serde_json::from_str(&request_text)?;
    write_frame(&mut stream, &request).await?;
    let response = read_frame(&mut stream)
        .await?
        .ok_or("connection closed before response")?;
    std::fs::write(response_path, serde_json::to_string(&response)?)?;

    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
