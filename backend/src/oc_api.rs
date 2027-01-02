//! E03.02 — minimal loopback client for the official OpenCode server API
//! (`opencode serve`, OpenAPI at `/openapi.json`).
//!
//! Hand-written HTTP/1.1 over a tokio `TcpStream` so the integration adds
//! no dependency: one JSON request/response helper and one incremental
//! Server-Sent-Events reader (chunked transfer decoding included). The
//! server is only ever reached on 127.0.0.1 with the per-process server
//! password the Executor read from its own child; nothing here is exposed
//! to the browser.

use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decoded response head.
struct Head {
    status: u16,
    chunked: bool,
    content_length: Option<usize>,
}

fn parse_head(raw: &[u8]) -> Result<Head, String> {
    let text = String::from_utf8_lossy(raw);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or("empty response")?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("bad status line: {status_line}"))?;
    let mut chunked = false;
    let mut content_length = None;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("transfer-encoding:") {
            chunked = v.contains("chunked");
        } else if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse().ok();
        }
    }
    Ok(Head {
        status,
        chunked,
        content_length,
    })
}

/// Incremental body decoder: feeds raw socket bytes, yields payload bytes.
#[derive(Default)]
struct BodyDecoder {
    chunked: bool,
    raw: Vec<u8>,
    done: bool,
}

impl BodyDecoder {
    fn feed(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        if !self.chunked {
            out.extend_from_slice(bytes);
            return;
        }
        self.raw.extend_from_slice(bytes);
        loop {
            let Some(line_end) = find(&self.raw, b"\r\n") else {
                return;
            };
            let size_text = String::from_utf8_lossy(&self.raw[..line_end]).to_string();
            let size_hex = size_text.split(';').next().unwrap_or("").trim().to_string();
            let Ok(size) = usize::from_str_radix(&size_hex, 16) else {
                self.done = true;
                return;
            };
            if size == 0 {
                self.done = true;
                return;
            }
            let need = line_end + 2 + size + 2;
            if self.raw.len() < need {
                return;
            }
            out.extend_from_slice(&self.raw[line_end + 2..line_end + 2 + size]);
            self.raw.drain(..need);
        }
    }
}

#[derive(Clone)]
pub struct Api {
    pub port: u16,
    auth: String,
}

impl Api {
    pub fn new(port: u16, password: &str) -> Self {
        Api {
            port,
            auth: format!("Basic {}", b64(format!("opencode:{password}").as_bytes())),
        }
    }

    /// The login as it is sent, which must not be shown either.
    pub fn basic_credential(&self) -> &str {
        self.auth.trim_start_matches("Basic ")
    }

    fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        accept: &str,
    ) -> Vec<u8> {
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: {}\r\nAccept: {accept}\r\nConnection: close\r\n",
            self.port, self.auth
        );
        if body.is_some() {
            head.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                payload.len()
            ));
        }
        head.push_str("\r\n");
        let mut out = head.into_bytes();
        out.extend_from_slice(payload.as_bytes());
        out
    }

    /// One JSON request/response. A 2xx/4xx body is parsed as JSON (empty body → null).
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<(u16, Value), String> {
        let work = async {
            let mut stream = TcpStream::connect(("127.0.0.1", self.port))
                .await
                .map_err(|e| format!("connect: {e}"))?;
            stream
                .write_all(&self.request_bytes(method, path, body, "application/json"))
                .await
                .map_err(|e| format!("write: {e}"))?;
            let mut all = Vec::new();
            stream
                .read_to_end(&mut all)
                .await
                .map_err(|e| format!("read: {e}"))?;
            let split = find(&all, b"\r\n\r\n").ok_or("incomplete response head")?;
            let head = parse_head(&all[..split])?;
            let mut dec = BodyDecoder {
                chunked: head.chunked,
                ..Default::default()
            };
            let mut payload = Vec::new();
            dec.feed(&all[split + 4..], &mut payload);
            if let Some(len) = head.content_length {
                payload.truncate(len);
            }
            let value = if payload.iter().all(|b| b.is_ascii_whitespace()) {
                Value::Null
            } else {
                serde_json::from_slice(&payload).map_err(|e| format!("json: {e}"))?
            };
            Ok::<_, String>((head.status, value))
        };
        tokio::time::timeout(timeout, work)
            .await
            .map_err(|_| format!("{method} {path} timed out"))?
    }

    /// Open the SSE feed (`GET /api/event`).
    pub async fn open_events(&self) -> Result<EventStream, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .await
            .map_err(|e| format!("connect: {e}"))?;
        stream
            .write_all(&self.request_bytes("GET", "/api/event", None, "text/event-stream"))
            .await
            .map_err(|e| format!("write: {e}"))?;
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let split = loop {
            if let Some(p) = find(&buf, b"\r\n\r\n") {
                break p;
            }
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                return Err("event stream closed before response head".to_string());
            }
            buf.extend_from_slice(&tmp[..n]);
        };
        let head = parse_head(&buf[..split])?;
        if head.status != 200 {
            return Err(format!("event stream refused: HTTP {}", head.status));
        }
        let mut es = EventStream {
            stream,
            decoder: BodyDecoder {
                chunked: head.chunked,
                ..Default::default()
            },
            text: Vec::new(),
        };
        let rest = buf[split + 4..].to_vec();
        es.decoder.feed(&rest, &mut es.text);
        Ok(es)
    }
}

pub struct EventStream {
    stream: TcpStream,
    decoder: BodyDecoder,
    text: Vec<u8>,
}

impl EventStream {
    fn take_event(&mut self) -> Option<Value> {
        loop {
            let end = find(&self.text, b"\n\n")
                .or_else(|| find(&self.text, b"\r\n\r\n").map(|p| p + 2))?;
            let block: Vec<u8> = self.text.drain(..end + 2).collect();
            let block = String::from_utf8_lossy(&block);
            let mut data = String::new();
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(rest.trim_start());
                }
            }
            if data.is_empty() {
                continue; // comment / keep-alive block
            }
            if let Ok(value) = serde_json::from_str::<Value>(&data) {
                return Some(value);
            }
        }
    }

    /// Next decoded event; `Ok(None)` means the server closed the stream.
    pub async fn next_event(&mut self) -> Result<Option<Value>, String> {
        loop {
            if let Some(ev) = self.take_event() {
                return Ok(Some(ev));
            }
            if self.decoder.done {
                return Ok(None);
            }
            let mut tmp = [0u8; 8192];
            let n = self
                .stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                return Ok(None);
            }
            let mut out = Vec::new();
            self.decoder.feed(&tmp[..n], &mut out);
            self.text.extend_from_slice(&out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn base64_matches_reference_vectors() {
        assert_eq!(b64(b"opencode:pw"), "b3BlbmNvZGU6cHc=");
        assert_eq!(b64(b"a"), "YQ==");
        assert_eq!(b64(b"ab"), "YWI=");
        assert_eq!(b64(b"abc"), "YWJj");
    }

    #[test]
    fn chunked_decoder_handles_split_chunks() {
        let mut d = BodyDecoder {
            chunked: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        d.feed(b"5\r\nhel", &mut out);
        assert!(out.is_empty());
        d.feed(b"lo\r\n3\r\n wo\r\n0\r\n\r\n", &mut out);
        assert_eq!(out, b"hello wo");
        assert!(d.done);
    }

    #[tokio::test]
    async fn request_and_sse_against_loopback_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                assert!(req.contains("Authorization: Basic b3BlbmNvZGU6cHc="));
                if req.starts_with("GET /api/event") {
                    s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").await.unwrap();
                    let a = "data: {\"type\":\"server.connected\"}\n\n";
                    s.write_all(format!("{:x}\r\n{a}\r\n", a.len()).as_bytes())
                        .await
                        .unwrap();
                    let b =
                        "data: {\"type\":\"session.text.delta\",\"data\":{\"delta\":\"hi\"}}\n\n";
                    s.write_all(format!("{:x}\r\n{b}\r\n", b.len()).as_bytes())
                        .await
                        .unwrap();
                    s.write_all(b"0\r\n\r\n").await.unwrap();
                } else {
                    let body = "{\"data\":{\"id\":\"ses_x\"}}";
                    s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                }
            }
        });
        let api = Api::new(port, "pw");
        let (status, v) = api
            .request(
                "POST",
                "/api/session",
                Some(&serde_json::json!({"a": 1})),
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(status, 200);
        assert_eq!(v["data"]["id"], "ses_x");
        let mut es = api.open_events().await.unwrap();
        assert_eq!(
            es.next_event().await.unwrap().unwrap()["type"],
            "server.connected"
        );
        assert_eq!(
            es.next_event().await.unwrap().unwrap()["data"]["delta"],
            "hi"
        );
        assert!(es.next_event().await.unwrap().is_none());
    }
}
