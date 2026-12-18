use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    port
}

#[test]
fn healthz_endpoint_over_actual_tcp() {
    let port = ephemeral_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-hq-poc"))
        .env("PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn agent-hq-poc binary");

    // Wait until the real TCP listener accepts connections.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ready = false;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            panic!("server exited early with status {status}");
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "server did not listen on 127.0.0.1:{port} within 10s");

    // Send a real HTTP request over a real TCP connection and read the reply.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .expect("write HTTP request");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read HTTP response");

    // Always stop the server, even if an assertion below would fail.
    let _ = child.kill();
    let _ = child.wait();

    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("response must contain header/body separator");
    let status_line = head.lines().next().unwrap_or("");
    assert!(
        status_line.contains("200"),
        "expected 200 status, got: {status_line}"
    );
    let headers = head.to_lowercase();
    assert!(
        headers.contains("content-type: application/json"),
        "expected JSON content type, got headers:\n{head}"
    );
    let json: serde_json::Value = serde_json::from_str(body).expect("body must be valid JSON");
    assert_eq!(json["status"], "ok");
    assert_eq!(json["service"], "agent-hq-poc");
}
