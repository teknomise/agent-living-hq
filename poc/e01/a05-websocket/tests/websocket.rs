use futures_util::{SinkExt, StreamExt};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    port
}

#[tokio::test]
async fn websocket_echo_over_actual_tcp() {
    let port = ephemeral_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-hq-poc"))
        .env("PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn agent-hq-poc binary");

    // Bounded startup wait: the real TCP listener must accept connections.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut ready = false;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            panic!("server exited early with status {status}");
        }
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "server did not listen on 127.0.0.1:{port} within 10s");

    // Actual WebSocket handshake, text exchange, and close over the real
    // TCP connection. The server child is always stopped below, before
    // assertions, so a failure cannot leave a process behind.
    let exchange = async {
        let url = format!("ws://127.0.0.1:{port}/ws");
        let (mut client, _response) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(&url),
        )
        .await
        .map_err(|_| "websocket handshake timed out")?
        .map_err(|err| err.to_string())?;

        tokio::time::timeout(
            Duration::from_secs(10),
            client.send(Message::Text("AGENT_HQ_WS_PING".to_string().into())),
        )
        .await
        .map_err(|_| "websocket send timed out")?
        .map_err(|err| err.to_string())?;

        let reply = tokio::time::timeout(Duration::from_secs(10), client.next())
            .await
            .map_err(|_| "websocket receive timed out")?
            .ok_or_else(|| "websocket closed before reply".to_string())?
            .map_err(|err| err.to_string())?;

        let _ = tokio::time::timeout(Duration::from_secs(5), client.close(None)).await;
        Ok::<Message, String>(reply)
    };

    let reply = exchange.await;
    let _ = child.kill();
    let _ = child.wait();

    let reply = reply.expect("websocket exchange must succeed");
    assert_eq!(
        reply,
        Message::Text("AGENT_HQ_WS_PING".to_string().into()),
        "server must echo the exact text payload"
    );
}
