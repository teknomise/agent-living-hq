//! E02 foundation integration tests (T2-T5):
//! authentication (H3), workspace registry (H2), agent profile.
//! Real processes: SurrealDB (staged binary) + agent-hq-server (CP).
//! The Executor is not needed for these routes and is not started.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

static COUNTER: AtomicU64 = AtomicU64::new(1);
const OWNER_PASSWORD: &str = "correct-horse-test-pass";
const BOB_TOKEN: &str = "bob-token-1";

fn server_bin() -> &'static str {
    env!("CARGO_BIN_EXE_agent-hq-server")
}

fn surreal_bin() -> String {
    std::env::var("AHQ_SURREAL_BIN")
        .or_else(|_| std::env::var("POC07_SURREAL_BIN"))
        .unwrap_or_else(|_| "/workspace/poc07run/bin/surreal".to_string())
}

fn free_port() -> u16 {
    // Above the ports the kernel gives to outgoing connections: any of those could be taken again
    // before the process this port is for binds it.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(61_000);
    loop {
        let port = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(port >= 61_000, "no port left");
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

struct Harness {
    dir: PathBuf,
    state_dir: PathBuf,
    workspace_root: PathBuf,
    identity_file: PathBuf,
    port: u16,
    surreal_port: u16,
    surreal: Option<Child>,
    server: Option<Child>,
    with_initial_password: bool,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut c) = self.server.take() {
            let _ = c.start_kill();
        }
        if let Some(mut c) = self.surreal.take() {
            let _ = c.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    async fn start(with_initial_password: bool) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("e02-foundation-{}-{n}", std::process::id()));
        let state_dir = dir.join("state");
        let workspace_root = dir.join("wsroot");
        std::fs::create_dir_all(&state_dir).expect("state dir");
        std::fs::create_dir_all(workspace_root.join("proj-a")).expect("proj-a");
        std::fs::create_dir_all(workspace_root.join("proj-b")).expect("proj-b");
        // Symlink inside the root pointing OUTSIDE it (escape fixture).
        let outside = dir.join("outside-secret");
        std::fs::create_dir_all(&outside).expect("outside dir");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, workspace_root.join("escape-link"))
            .expect("symlink escape");
        let identity_file = state_dir.join("cp.identity");

        let surreal_port = free_port();
        let slog = std::fs::File::create(dir.join("surreal.log")).expect("surreal log");
        let serr = slog.try_clone().expect("clone log");
        let mut surreal = Command::new(surreal_bin())
            .args([
                "start",
                "--user",
                "root",
                "--pass",
                "e02-synthetic-pass",
                "--bind",
                &format!("127.0.0.1:{surreal_port}"),
                &format!("surrealkv://{}", state_dir.join("surreal-data").display()),
            ])
            .stdout(std::process::Stdio::from(slog))
            .stderr(std::process::Stdio::from(serr))
            .spawn()
            .unwrap_or_else(|e| {
                panic!(
                    "spawn surreal {}: {e} (stage the POC02.2-verified binary per README)",
                    surreal_bin()
                )
            });
        let t0 = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", surreal_port))
                .await
                .is_ok()
            {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(30),
                "surreal start timeout"
            );
            if matches!(surreal.try_wait(), Ok(Some(_))) {
                panic!("surreal exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let mut h = Harness {
            dir: dir.clone(),
            state_dir: state_dir.clone(),
            workspace_root: workspace_root.clone(),
            identity_file: identity_file.clone(),
            port: 0,
            surreal_port,
            surreal: Some(surreal),
            server: None,
            with_initial_password,
        };
        h.spawn_server().await;
        h
    }

    async fn spawn_server(&mut self) {
        self.port = free_port();
        let port = self.port;
        let log =
            std::fs::File::create(self.dir.join(format!("server-{port}.log"))).expect("server log");
        let err = log.try_clone().expect("clone log");
        let mut cmd = Command::new(server_bin());
        cmd.env("POC01_HTTP_PORT", port.to_string())
            .env("POC01_SOCKET_DIR", self.dir.join("ipc"))
            .env("POC01_CP_IDENTITY_FILE", &self.identity_file)
            .env(
                "AHQ_SURREAL_URL",
                format!("ws://127.0.0.1:{}", self.surreal_port),
            )
            .env("AHQ_SURREAL_NS", "e02ns")
            .env("AHQ_SURREAL_DB", "e02")
            .env("AHQ_SURREAL_USER", "root")
            .env("AHQ_SURREAL_PASS", "e02-synthetic-pass")
            .env("AHQ_WORKSPACE_ROOT", &self.workspace_root)
            .env("POC07_TOKENS", format!("bob:{BOB_TOKEN}"))
            .stdout(std::process::Stdio::from(log))
            .stderr(std::process::Stdio::from(err));
        if self.with_initial_password {
            cmd.env("AHQ_INITIAL_OWNER_PASSWORD", OWNER_PASSWORD)
                .env("AHQ_INITIAL_OWNER_PRINCIPAL", "owner");
        }
        let mut child = cmd.spawn().expect("spawn server");
        let t0 = Instant::now();
        loop {
            if http_raw_full(port, "GET", "/healthz", None, &[], &[])
                .await
                .map(|(s, _, _)| s)
                == Ok(200)
            {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(60),
                "server start timeout"
            );
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("server exited during startup (see server log)");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.server = Some(child);
    }

    async fn restart_server(&mut self) {
        if let Some(mut child) = self.server.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.with_initial_password = false;
        self.spawn_server().await;
    }
}

async fn http_raw_full(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
    _unused: &[(&str, &str)],
) -> Result<(u16, String, String), String> {
    let body_str = body.map(|v| v.to_string()).unwrap_or_default();
    // A caller-supplied `host` header replaces the default (needed to model a
    // browser reaching the CP through the Vite proxy: Origin == Host).
    let has_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    if !has_host {
        request.push_str("Host: localhost\r\n");
    }
    for (k, v) in headers {
        request.push_str(&format!("{k}: {v}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
        body_str.len()
    ));
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut raw))
        .await
        .map_err(|_| "http timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed http: {text}"))?;
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("bad status: {head}"))?;
    let body_text = if head.to_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked(rest)
    } else {
        rest.to_string()
    };
    Ok((status, head.to_string(), body_text))
}

fn decode_chunked(rest: &str) -> String {
    let mut out = String::new();
    let mut remaining = rest;
    loop {
        let Some(nl) = remaining.find("\r\n") else {
            return out;
        };
        let Ok(size) = usize::from_str_radix(remaining[..nl].trim(), 16) else {
            return out;
        };
        if size == 0 {
            return out;
        }
        let start = nl + 2;
        let end = (start + size).min(remaining.len());
        out.push_str(&remaining[start..end]);
        remaining = &remaining[end..];
        if let Some(stripped) = remaining.strip_prefix("\r\n") {
            remaining = stripped;
        }
    }
}

async fn http_call(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
) -> (u16, String, Value) {
    let (status, head, text) = http_raw_full(port, method, path, body, headers, &[])
        .await
        .unwrap_or_else(|e| panic!("http {method} {path} failed: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, head, value)
}

fn cookie_header(token: &str) -> (String, String) {
    ("cookie".to_string(), format!("ahq_session={token}"))
}

fn extract_session_token(head: &str) -> String {
    for line in head.lines() {
        let lower = line.to_lowercase();
        if let Some(pos) = lower.find("ahq_session=") {
            let rest = &line[pos + "ahq_session=".len()..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            assert!(!token.is_empty(), "empty session token in head: {head}");
            assert!(
                lower.contains("httponly"),
                "cookie must be HttpOnly: {head}"
            );
            return token;
        }
    }
    panic!("no ahq_session cookie in response head: {head}");
}

async fn login(h: &Harness, password: &str) -> (u16, String, Value) {
    http_call(
        h.port,
        "POST",
        "/auth/login",
        Some(&json!({"principal": "owner", "password": password})),
        &[],
    )
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f01_authentication_lifecycle() {
    let h = Harness::start(true).await;
    // Wrong password -> generic 401 (twice, counted toward rate limit).
    for _ in 0..2 {
        let (status, _, _) = login(&h, "wrong-password").await;
        assert_eq!(status, 401);
    }
    // Correct login -> 200 + HttpOnly cookie.
    let (status, head, body) = login(&h, OWNER_PASSWORD).await;
    assert_eq!(status, 200, "login body={body}");
    assert_eq!(body["principal"], json!("owner"));
    let token1 = extract_session_token(&head);

    // Session validates server-side.
    let (mstatus, _, me) = http_call(h.port, "GET", "/me", None, &[cookie_header(&token1)]).await;
    assert_eq!(mstatus, 200, "me={me}");
    assert_eq!(me["principal"], json!("owner"));

    // Rate limiting: 5 fresh failures lock the 6th attempt (429).
    for _ in 0..5 {
        let (s, _, _) = login(&h, "another-wrong").await;
        assert_eq!(s, 401);
    }
    let (rl_status, _, _) = login(&h, "yet-another-wrong").await;
    assert_eq!(rl_status, 429, "rate limit not enforced");

    // Logout revokes; the old cookie is dead afterwards. (Rate limit is
    // per failure count — logout/login success path uses a fresh token
    // from a new login after revocation of the first.)
    let (lstatus, _, _) = http_call(
        h.port,
        "POST",
        "/auth/logout",
        None,
        &[
            cookie_header(&token1),
            ("x-ahq-csrf".to_string(), "1".to_string()),
        ],
    )
    .await;
    assert_eq!(lstatus, 200);
    let (after_status, _, _) =
        http_call(h.port, "GET", "/me", None, &[cookie_header(&token1)]).await;
    assert_eq!(after_status, 401, "revoked session still accepted");
    println!("F01 PASS (auth lifecycle incl. rate limit + revocation)");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f02_workspace_registry_security() {
    let h = Harness::start(true).await;
    let (status, head, _) = login(&h, OWNER_PASSWORD).await;
    assert_eq!(status, 200);
    let token = extract_session_token(&head);
    let cookie = cookie_header(&token);
    let csrf: (String, String) = ("x-ahq-csrf".to_string(), "1".to_string());

    // Anonymous list is refused.
    let (astatus, _, _) = http_call(h.port, "GET", "/workspaces", None, &[]).await;
    assert_eq!(astatus, 401);

    // Missing CSRF header on cookie-auth mutation -> 403.
    let (cstatus, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-a"})),
        &[cookie.clone()],
    )
    .await;
    assert_eq!(cstatus, 403, "CSRF-less mutation accepted");

    // Valid registration.
    let (rstatus, _, created) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-a"})),
        &[cookie.clone(), csrf.clone()],
    )
    .await;
    assert_eq!(rstatus, 201, "register={created}");
    let ws_id = created["id"].as_str().expect("workspace id").to_string();
    assert!(created["canonical_path"]
        .as_str()
        .unwrap_or("")
        .ends_with("proj-a"));

    // Duplicate registration -> 409.
    let (dstatus, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-a"})),
        &[cookie.clone(), csrf.clone()],
    )
    .await;
    assert_eq!(dstatus, 409);

    // Traversal + absolute-looking names refused.
    for bad in ["../outside-secret", "..", ".", "a/b", "/etc"] {
        let (bst, _, _) = http_call(
            h.port,
            "POST",
            "/workspaces",
            Some(&json!({"name": bad})),
            &[cookie.clone(), csrf.clone()],
        )
        .await;
        assert_eq!(bst, 400, "bad name {bad} accepted with {bst}");
    }
    // Symlink escape refused.
    let (sstatus, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "escape-link"})),
        &[cookie.clone(), csrf.clone()],
    )
    .await;
    assert_eq!(sstatus, 403, "symlink escape accepted");

    // List + select + persistence shape.
    let (lstatus, _, list) = http_call(h.port, "GET", "/workspaces", None, &[cookie.clone()]).await;
    assert_eq!(lstatus, 200);
    let ids: Vec<&str> = list["workspaces"]
        .as_array()
        .expect("workspaces array")
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert_eq!(ids, vec![ws_id.as_str()]);

    let (sel_status, _, sel) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &[cookie.clone(), csrf.clone()],
    )
    .await;
    assert_eq!(sel_status, 200, "select={sel}");

    let (mstatus, _, me) = http_call(h.port, "GET", "/me", None, &[cookie.clone()]).await;
    assert_eq!(mstatus, 200);
    assert_eq!(me["workspace_id"], json!(ws_id));

    // Bob (static token, different principal) sees none of owner's.
    let (bstatus, _, blist) = http_call(
        h.port,
        "GET",
        "/workspaces",
        None,
        &[("authorization".to_string(), format!("Bearer {BOB_TOKEN}"))],
    )
    .await;
    assert_eq!(bstatus, 200);
    assert_eq!(blist["workspaces"].as_array().map(|a| a.len()), Some(0));
    let (bsel, _, _) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &[
            ("authorization".to_string(), format!("Bearer {BOB_TOKEN}")),
            ("x-ahq-csrf".to_string(), "1".to_string()),
        ],
    )
    .await;
    assert_eq!(bsel, 403, "cross-owner selection accepted");
    println!("F02 PASS workspace={ws_id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f03_profile_and_restart_persistence() {
    let mut h = Harness::start(true).await;
    let (status, head, _) = login(&h, OWNER_PASSWORD).await;
    assert_eq!(status, 200);
    let token = extract_session_token(&head);
    let cookie = cookie_header(&token);

    let (pstatus, _, profile) =
        http_call(h.port, "GET", "/agent-profile", None, &[cookie.clone()]).await;
    assert_eq!(pstatus, 200, "profile={profile}");
    assert_eq!(profile["principal"], json!("owner"));
    assert_eq!(profile["provenance"], json!("initial-provisioning"));
    let revision_before = profile["revision"].as_i64().expect("revision");

    // Register + select a workspace, then restart CP without the
    // initial-password env (provisioning must be skipped: user exists).
    let (rstatus, _, created) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &[cookie.clone(), ("x-ahq-csrf".to_string(), "1".to_string())],
    )
    .await;
    assert_eq!(rstatus, 201, "register={created}");
    let ws_id = created["id"].as_str().expect("workspace id").to_string();
    let (sel_status, _, _) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &[cookie.clone(), ("x-ahq-csrf".to_string(), "1".to_string())],
    )
    .await;
    assert_eq!(sel_status, 200);

    h.restart_server().await;

    // Old session token still validates (DB-backed), profile and
    // selection are intact after restart.
    let (mstatus, _, me) = http_call(h.port, "GET", "/me", None, &[cookie.clone()]).await;
    assert_eq!(mstatus, 200, "me after restart={me}");
    assert_eq!(me["workspace_id"], json!(ws_id));
    let (p2status, _, profile2) =
        http_call(h.port, "GET", "/agent-profile", None, &[cookie.clone()]).await;
    assert_eq!(p2status, 200);
    assert_eq!(profile2["revision"], json!(revision_before));
    assert_eq!(
        profile2["routing"].get("mode").and_then(|v| v.as_str()),
        Some("default")
    );
    println!("F03 PASS workspace={ws_id} profile_revision={revision_before}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f04_password_storage_and_anon_denial() {
    let h = Harness::start(true).await;
    // Anonymous access to every protected route class is refused.
    for (method, path, body) in [
        ("GET", "/me", None),
        ("GET", "/workspaces", None),
        ("GET", "/agent-profile", None),
        ("POST", "/workspaces", Some(json!({"name": "proj-a"}))),
    ] {
        let (status, _, _) = http_call(h.port, method, path, body.as_ref(), &[]).await;
        assert_eq!(status, 401, "anonymous {method} {path} accepted");
    }
    // Password at rest is an Argon2id PHC string, never plaintext:
    // inspect the DB file bytes for the plaintext password.
    let (status, _, _) = login(&h, OWNER_PASSWORD).await;
    assert_eq!(status, 200);
    let db_path = h.state_dir.join("surreal-data");
    // SurrealKV stores data in the directory tree; scan its files.
    fn contains_bytes(path: &Path, needle: &[u8]) -> bool {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    if contains_bytes(&entry.path(), needle) {
                        return true;
                    }
                }
            }
            false
        } else if let Ok(bytes) = std::fs::read(path) {
            bytes.windows(needle.len()).any(|w| w == needle)
        } else {
            false
        }
    }
    assert!(
        !contains_bytes(&db_path, OWNER_PASSWORD.as_bytes()),
        "plaintext owner password found in SurrealDB data files"
    );
    println!("F04 PASS (anon denied; password not plaintext at rest)");
}

/// AHQ-E02.1-R1 FIX-01: the CSRF contract exercised with REAL browser-style
/// headers (Origin + Host + x-ahq-csrf). Earlier suites sent no Origin, which
/// is why a proxy that rewrote Host (Vite `changeOrigin:true`) went unnoticed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f05_csrf_origin_host_contract() {
    let h = Harness::start(true).await;
    let (status, head, _) = login(&h, OWNER_PASSWORD).await;
    assert_eq!(status, 200);
    let token = extract_session_token(&head);
    let cookie = cookie_header(&token);
    let csrf: (String, String) = ("x-ahq-csrf".to_string(), "1".to_string());
    // A browser at http://127.0.0.1:3000 behind a Host-preserving dev proxy.
    let host = |v: &str| ("host".to_string(), v.to_string());
    let origin = |v: &str| ("origin".to_string(), v.to_string());
    let good = |c: &(String, String)| {
        vec![
            c.clone(),
            csrf.clone(),
            host("127.0.0.1:3000"),
            origin("http://127.0.0.1:3000"),
        ]
    };

    // 1. Valid Origin + Host (+ CSRF header) on a cookie mutation succeeds.
    let (rstatus, _, created) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-a"})),
        &good(&cookie),
    )
    .await;
    assert_eq!(rstatus, 201, "same-origin registration rejected: {created}");
    let ws_id = created["id"].as_str().expect("workspace id").to_string();

    // 2. Workspace selection succeeds, the server stores it, and a fresh
    //    read (what a reload does) returns the same selection.
    let (sel, _, selbody) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &good(&cookie),
    )
    .await;
    assert_eq!(sel, 200, "same-origin selection rejected: {selbody}");
    let (mstatus, _, me) = http_call(
        h.port,
        "GET",
        "/me",
        None,
        &[
            cookie.clone(),
            host("127.0.0.1:3000"),
            origin("http://127.0.0.1:3000"),
        ],
    )
    .await;
    assert_eq!(mstatus, 200);
    assert_eq!(me["workspace_id"], json!(ws_id), "selection not persisted");

    // 3. Foreign Origin is rejected and changes nothing.
    let foreign = [
        cookie.clone(),
        csrf.clone(),
        host("127.0.0.1:3000"),
        origin("http://evil.example"),
    ];
    let (fstatus, _, fbody) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &foreign,
    )
    .await;
    assert_eq!(fstatus, 403, "foreign origin accepted: {fbody}");
    assert_eq!(fbody["error_code"], json!("CSRF_FAILED"));
    let (fsel, _, _) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &foreign,
    )
    .await;
    assert_eq!(fsel, 403, "foreign origin selection accepted");

    // 4. The original defect: Host rewritten to the upstream authority while
    //    the browser Origin stays on the dev-server authority -> rejected.
    let (hstatus, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &[
            cookie.clone(),
            csrf.clone(),
            host(&format!("127.0.0.1:{}", h.port)),
            origin("http://127.0.0.1:3000"),
        ],
    )
    .await;
    assert_eq!(hstatus, 403, "Host/Origin mismatch accepted");

    // 5. Malformed / hostile Origin values are rejected per contract
    //    (exact authority match; no prefix, suffix, userinfo or path tricks).
    for bad in [
        "null",
        "garbage",
        "",
        "http://",
        "http://127.0.0.1:3000.evil.example",
        "http://127.0.0.1:30001",
        "http://127.0.0.1:3000@evil.example",
        "http://127.0.0.1:3000/extra",
        "http://evil.example/127.0.0.1:3000",
    ] {
        let (bst, _, _) = http_call(
            h.port,
            "POST",
            "/workspaces",
            Some(&json!({"name": "proj-b"})),
            &[
                cookie.clone(),
                csrf.clone(),
                host("127.0.0.1:3000"),
                origin(bad),
            ],
        )
        .await;
        assert_eq!(bst, 403, "malformed Origin {bad:?} accepted with {bst}");
    }
    // Missing CSRF header is still rejected even with a perfect Origin/Host.
    let (nc, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &[
            cookie.clone(),
            host("127.0.0.1:3000"),
            origin("http://127.0.0.1:3000"),
        ],
    )
    .await;
    assert_eq!(nc, 403, "mutation without x-ahq-csrf accepted");
    // None of the rejected mutations created anything.
    let (_, _, list) = http_call(h.port, "GET", "/workspaces", None, &[cookie.clone()]).await;
    assert_eq!(list["workspaces"].as_array().map(|a| a.len()), Some(1));

    // 6. No authentication -> 401 even with a perfect Origin/Host/CSRF.
    let anon = [
        csrf.clone(),
        host("127.0.0.1:3000"),
        origin("http://127.0.0.1:3000"),
    ];
    let (a1, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &anon,
    )
    .await;
    assert_eq!(a1, 401, "unauthenticated registration accepted");
    let (a2, _, _) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &anon,
    )
    .await;
    assert_eq!(a2, 401, "unauthenticated selection accepted");

    // 7. A revoked session cannot mutate, even with a perfect Origin/Host/CSRF.
    let (lstatus, _, _) = http_call(h.port, "POST", "/auth/logout", None, &good(&cookie)).await;
    assert_eq!(lstatus, 200, "same-origin logout rejected");
    let (r1, _, _) = http_call(
        h.port,
        "PUT",
        "/me/workspace",
        Some(&json!({"workspace_id": ws_id})),
        &good(&cookie),
    )
    .await;
    assert_eq!(r1, 401, "revoked session still mutates (selection)");
    let (r2, _, _) = http_call(
        h.port,
        "POST",
        "/workspaces",
        Some(&json!({"name": "proj-b"})),
        &good(&cookie),
    )
    .await;
    assert_eq!(r2, 401, "revoked session still mutates (registration)");
    println!("F05 PASS (CSRF Origin/Host contract incl. foreign/malformed/anon/revoked)");
}
