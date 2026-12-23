
// ============================================================================================
// AHQ-E04-B1-R3 independent review tests (HTTP level, real server + executor + SurrealDB, FAKE runtime)
// ============================================================================================
use std::sync::{Arc, Mutex};

fn ws_pid(h: &Harness, name: &str) -> Option<i32> {
    std::fs::read_to_string(h.workspace_root.join("e03-ws").join(name))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

async fn journal(h: &Harness) -> agent_hq_backend::journal::Journal {
    agent_hq_backend::journal::Journal::connect(
        &format!("ws://127.0.0.1:{}", h.surreal_port),
        "e03ns",
        "e03",
        "root",
        "e03-synthetic-pass",
    )
    .await
    .expect("journal")
}

async fn post(h: &Harness, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    h.call(cookie, "POST", path, Some(&body)).await
}

async fn view(h: &Harness, cookie: &str, sid: &str) -> Value {
    h.call(cookie, "GET", &format!("/sessions/{sid}"), None).await.1
}

fn heartbeat_len(h: &Harness) -> u64 {
    std::fs::metadata(h.workspace_root.join("e03-ws/tool-heartbeat.log"))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// The runtime process dies by itself (crash / OOM kill) while a tool it started is still working in
/// the workspace. HQ must not call the attempt ended and must not open a second execution.
async fn runtime_dies_tool_survives(prompt: &str) {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, v) = post(&h, &cookie, "/sessions",
        json!({"workspace_id": wid, "prompt": prompt, "client_request_id": "req-r3-crash-01"})).await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    let (root, tool) = loop {
        let v = view(&h, &cookie, &sid).await;
        if v["native_session_id"].is_string() {
            if let (Some(r), Some(t)) = (ws_pid(&h, "fake-server.pid"), ws_pid(&h, "tool.pid")) {
                if pid_alive(t) && heartbeat_len(&h) > 0 {
                    break (r, t);
                }
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!("R3 root={root} tool={tool} tool_sid={} root_sid={}", unsafe { libc::getsid(tool) }, unsafe { libc::getsid(root) });
    // Closure of E04.01: the safety invariant itself. While a process of the attempt lives, or is
    // not proven stopped, the claim stays and a follow-up is refused. Once the stop is proven, a
    // follow-up is allowed. Checked without a pause from the moment the runtime is killed.
    let j = journal(&h).await;
    unsafe { libc::kill(root, libc::SIGKILL) };
    let (t0, mut refused, mut tool_died) = (Instant::now(), 0, None);
    let accepted = loop {
        let n = refused;
        // The order of each round matters: the claim and the answer are read BEFORE the process.
        let claim = j.active_claim(&sid).await.unwrap();
        let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"),
            json!({"prompt": "HOLD second instruction", "client_request_id": format!("req-r3-crash-n{n:04}")})).await;
        let alive = pid_alive(tool);
        if !alive && tool_died.is_none() {
            tool_died = Some(t0.elapsed());
        }
        assert!(claim.is_some() || !alive, "claim released while a process of the attempt is still alive");
        if s == 201 {
            assert!(!alive, "follow-up accepted while a process of the attempt is still alive");
            break Some(t0.elapsed());
        }
        assert_eq!(s, 409, "{f}");
        assert_eq!(h.spawn_count(), 1, "a refused follow-up spawns nothing");
        refused += 1;
        if alive && t0.elapsed() > Duration::from_secs(13) {
            break None;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{f}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let first = view(&h, &cookie, &sid).await["attempts"][0].clone();
    println!(
        "R3 invariant: refused={refused} tool_died={tool_died:?} accepted={accepted:?} phase={} report={}",
        first["phase"], first["report"]
    );
    if accepted.is_none() {
        // Still alive: nothing may have ended. Ending it is what unblocks the session.
        assert_eq!(first["terminal"], json!(false), "{first}");
        unsafe { libc::kill(tool, libc::SIGKILL) };
        let t1 = Instant::now();
        while j.active_claim(&sid).await.unwrap().is_some() {
            assert!(t1.elapsed() < Duration::from_secs(20), "a proven stop releases the claim");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"),
            json!({"prompt": "HOLD second instruction", "client_request_id": "req-r3-crash-after"})).await;
        assert_eq!(s, 201, "{f}");
    }
    let first = view(&h, &cookie, &sid).await["attempts"][0].clone();
    assert_eq!(first["report"]["subtree_verified"], json!(true), "released with proof: {first}");
    assert_eq!(h.spawn_count(), 2);
    // The order, from the tool's own clock: its last sign of life comes before the recorded end.
    let beats = std::fs::read_to_string(h.workspace_root.join("e03-ws/tool-heartbeat.log")).unwrap();
    let last_beat = beats.lines().filter_map(|l| l.parse::<i64>().ok()).max().unwrap() / 1_000_000;
    let ended = first["ended_ms"].as_i64().unwrap();
    println!("R3 order: last_beat_ms={last_beat} ended_ms={ended}");
    assert!(last_beat <= ended, "the end was recorded before the tool stopped");
    let root2 = ws_pid(&h, "fake-server.pid").unwrap();
    unsafe { libc::kill(root2, libc::SIGKILL) };
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i1_runtime_dies_detached_tool_survives() {
    runtime_dies_tool_survives("TOOL DETACH long command").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i2_runtime_dies_same_session_tool_survives() {
    runtime_dies_tool_survives("TOOL NOHUP long command").await;
}

/// Control: the very same surviving tool, but stopped through HQ instead of a crash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i3_control_cancel_with_detached_tool_is_blocked() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions",
        json!({"workspace_id": wid, "prompt": "TOOL DETACH x", "client_request_id": "req-r3-ctl-001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while heartbeat_len(&h) == 0 || !view(&h, &cookie, &sid).await["native_session_id"].is_string() {
        assert!(t0.elapsed() < Duration::from_secs(40));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let (s, c) = post(&h, &cookie, &format!("/sessions/{sid}/cancel"), json!({})).await;
    println!("R3 cancel: http={s} {} report={}", c["cancellation"], c["attempts"][0]["report"]);
    assert_eq!(c["cancellation"]["stop_verified"], json!(false));
    let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"),
        json!({"prompt": "again", "client_request_id": "req-r3-ctl-002"})).await;
    assert_eq!((s, h.spawn_count()), (409, 1), "{f}");
}

/// CLI transport (fallback): the runtime ends normally but leaves a process behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i4_cli_normal_exit_leaves_process() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions",
        json!({"workspace_id": wid, "prompt": "LEFTOVER x", "client_request_id": "req-r3-cli-001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_secs(14)).await;
    let v = view(&h, &cookie, &sid).await;
    let tool = ws_pid(&h, "tool.pid").unwrap();
    println!("R3 cli: tool_alive={} status={} blocked={} report={}", pid_alive(tool), v["status"],
        v["identity"]["new_execution_blocked"], v["attempts"][0]["report"]);
    let ok = !pid_alive(tool) || v["identity"]["new_execution_blocked"] == json!(true);
    unsafe { libc::kill(tool, libc::SIGKILL) };
    assert!(ok, "claim released while a process of the attempt is still alive");
}

// ------------------------------------------------------------------ database answers that get lost

#[derive(Clone, Copy, PartialEq)]
enum Lose {
    /// The database gets and commits the statement; its answer never arrives.
    Answer,
    /// The statement itself never reaches the database.
    Request,
}

#[derive(Default)]
struct Ctl {
    marker: Option<(Vec<u8>, Lose)>,
    hole_until: Option<Instant>,
    hits: u32,
}

/// WebSocket-frame aware TCP proxy between the Control Plane and SurrealDB.
struct Proxy {
    port: u16,
    ctl: Arc<Mutex<Ctl>>,
}

async fn frame(r: &mut tokio::net::tcp::OwnedReadHalf) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut raw = vec![0u8; 2];
    r.read_exact(&mut raw).await?;
    let (masked, l7) = (raw[1] & 0x80 != 0, raw[1] & 0x7f);
    let ext = match l7 { 126 => 2, 127 => 8, _ => 0 };
    let mut b = vec![0u8; ext];
    r.read_exact(&mut b).await?;
    let len = match ext { 0 => l7 as usize, _ => b.iter().fold(0usize, |a, x| (a << 8) | *x as usize) };
    raw.extend(&b);
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask).await?;
        raw.extend(mask);
    }
    let mut p = vec![0u8; len];
    r.read_exact(&mut p).await?;
    raw.extend(&p);
    if masked {
        p.iter_mut().enumerate().for_each(|(i, x)| *x ^= mask[i % 4]);
    }
    Ok((raw, p))
}

async fn head(r: &mut tokio::net::tcp::OwnedReadHalf) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    while !v.ends_with(b"\r\n\r\n") {
        v.push(r.read_u8().await?);
    }
    Ok(v)
}

impl Proxy {
    async fn start(db: u16) -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let ctl = Arc::new(Mutex::new(Ctl::default()));
        let shared = ctl.clone();
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let Ok(s) = TcpStream::connect(("127.0.0.1", db)).await else { continue };
                let ((mut cr, mut cw), (mut sr, mut sw)) = (c.into_split(), s.into_split());
                let (a, b) = (shared.clone(), shared.clone());
                tokio::spawn(async move {
                    let h = head(&mut cr).await?;
                    sw.write_all(&h).await?;
                    loop {
                        let (raw, p) = frame(&mut cr).await?;
                        let lost = {
                            let mut k = a.lock().unwrap();
                            let hit = k.marker.as_ref().filter(|(m, _)| p.windows(m.len()).any(|w| w == &m[..])).map(|(_, l)| *l);
                            if hit.is_some() {
                                k.hits += 1;
                                k.marker = None;
                            }
                            if hit == Some(Lose::Answer) {
                                k.hole_until = Some(Instant::now() + Duration::from_millis(11_000));
                            }
                            hit == Some(Lose::Request)
                        };
                        if !lost {
                            sw.write_all(&raw).await?;
                        }
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, std::io::Error>(())
                });
                tokio::spawn(async move {
                    let h = head(&mut sr).await?;
                    cw.write_all(&h).await?;
                    loop {
                        let (raw, _) = frame(&mut sr).await?;
                        let hole = b.lock().unwrap().hole_until.is_some_and(|t| Instant::now() < t);
                        if !hole {
                            cw.write_all(&raw).await?;
                        }
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, std::io::Error>(())
                });
            }
        });
        Proxy { port, ctl }
    }

    fn lose(&self, marker: &str, what: Lose) {
        let mut c = self.ctl.lock().unwrap();
        c.marker = Some((marker.as_bytes().to_vec(), what));
        c.hits = 0;
    }

    fn hits(&self) -> u32 {
        self.ctl.lock().unwrap().hits
    }
}

async fn proxied() -> (Harness, Proxy, String, String) {
    let mut h = Harness::start_with("server").await;
    let p = Proxy::start(h.surreal_port).await;
    h.cp_db_port = Some(p.port);
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    (h, p, cookie, wid)
}

const OK1: &str = "Create A1.txt containing exactly OK. Do not modify any other file.";

/// F: the follow-up transaction commits but the answer is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_f1_followup_commit_answer_lost_no_duplicate_dispatch() {
    let (h, p, cookie, wid) = proxied().await;
    let (s, v) = post(&h, &cookie, "/sessions", json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-f1-0001"})).await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    p.lose("CREATE session_active_attempt", Lose::Answer);
    let msg = json!({"prompt": "HOLD second", "client_request_id": "req-r3-f1-0002"});
    let path = format!("/sessions/{sid}/messages");
    let (s, v) = post(&h, &cookie, &path, msg.clone()).await;
    let a = journal(&h).await.list_attempts(&sid).await.unwrap();
    println!("R3 F1 lost: http={s} code={} hits={} attempts={} phase={} spawns={}", v["error_code"], p.hits(), a.len(), a.last().unwrap().phase, h.spawn_count());
    assert_eq!((s, p.hits(), a.len(), h.spawn_count()), (503, 1, 2, 1), "{v}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // same request eight times at once, together with four different ones
    let calls = (0..12).map(|i| {
        let (h, cookie, path) = (&h, &cookie, &path);
        let body = if i < 8 { msg.clone() } else { json!({"prompt": "HOLD other", "client_request_id": format!("req-r3-f1-x{i:03}")}) };
        async move { post(h, cookie, path, body).await }
    });
    let r = futures_util::future::join_all(calls).await;
    println!("R3 F1 retry: {:?}", r.iter().map(|(s, v)| format!("{s}:{}", v["error_code"])).collect::<Vec<_>>());
    assert!(r[..8].iter().all(|(s, _)| *s == 200) && r[8..].iter().all(|(s, _)| *s == 409));
    h.wait_session(&cookie, &sid, "running", 30).await;
    assert_eq!(h.spawn_count(), 2);
    assert_eq!(journal(&h).await.list_attempts(&sid).await.unwrap().len(), 2);
}

/// F: the registration commits but the answer is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_f2_registration_answer_lost_no_duplicate_session() {
    let (h, p, cookie, wid) = proxied().await;
    p.lose("CREATE agent_session", Lose::Answer);
    let body = json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-f2-0001"});
    let (s, v) = post(&h, &cookie, "/sessions", body.clone()).await;
    println!("R3 F2 lost: http={s} code={} hits={} spawns={}", v["error_code"], p.hits(), h.spawn_count());
    assert_eq!((s, p.hits(), h.spawn_count()), (503, 1, 0));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (s, v) = post(&h, &cookie, "/sessions", body).await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, v["id"].as_str().unwrap(), "completed", 30).await;
    let (_, l) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!((l["sessions"].as_array().unwrap().len(), h.spawn_count()), (1, 1));
}

/// G: the process runs, the acknowledgement is lost in either direction.
async fn ack_lost(what: Lose) {
    let (h, p, cookie, wid) = proxied().await;
    p.lose("SET executor_session_id=$esid", what);
    let body = json!({"workspace_id": wid, "prompt": "HOLD first", "client_request_id": "req-r3-g-00001"});
    let (s, v) = post(&h, &cookie, "/sessions", body.clone()).await;
    println!("R3 G lost: http={s} code={} hits={} spawns={}", v["error_code"], p.hits(), h.spawn_count());
    assert_eq!((s, p.hits(), h.spawn_count()), (503, 1, 1), "{v}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (s, v) = post(&h, &cookie, "/sessions", body).await;
    assert_eq!(s, 200, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let run = h.wait_session(&cookie, &sid, "running", 30).await;
    let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"), json!({"prompt": "x", "client_request_id": "req-r3-g-00002"})).await;
    println!("R3 G follow-up: http={s} code={} bound={}", f["error_code"], run["attempts"][0]["executor_instance_id"]);
    assert_eq!((s, h.spawn_count()), (409, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_g1_ack_committed_answer_lost() {
    ack_lost(Lose::Answer).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_g2_ack_never_stored() {
    ack_lost(Lose::Request).await;
}

/// L: the database process is gone (connection refused), then comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_l1_database_gone_and_back() {
    let mut h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions", json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-l1-0001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let (_, v) = post(&h, &cookie, &format!("/sessions/{sid}/messages"), json!({"prompt": "HOLD x", "client_request_id": "req-r3-l1-0002"})).await;
    assert!(v["id"].is_string(), "{v}");
    h.wait_session(&cookie, &sid, "running", 30).await;
    let mut db = h.surreal.take().unwrap();
    db.kill().await.unwrap();
    let password = json!({"principal": "owner", "password": OWNER_PASSWORD});
    let login = raw(h.port, "POST", "/auth/login", Some(&password), &[]).await.unwrap();
    let list = h.call(&cookie, "GET", "/sessions", None).await;
    let get = h.call(&cookie, "GET", &format!("/sessions/{sid}"), None).await;
    let fu = post(&h, &cookie, &format!("/sessions/{sid}/messages"), json!({"prompt": "y", "client_request_id": "req-r3-l1-0003"})).await;
    let me = h.call(&cookie, "GET", "/me", None).await;
    println!("R3 L gone: login={} {} list={} {} get={} {} followup={} {} me={} {}", login.0, login.2, list.0, list.1, get.0, get.1, fu.0, fu.1, me.0, me.1);
    for s in [login.0, list.0, get.0, fu.0, me.0] {
        assert_eq!(s, 503);
    }
    let child = Command::new(surreal_bin())
        .args(["start", "--user", "root", "--pass", "e03-synthetic-pass", "--bind", &format!("127.0.0.1:{}", h.surreal_port),
            &format!("surrealkv://{}", h.state_dir.join("surreal-data").display())])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    h.surreal = Some(child);
    let t0 = Instant::now();
    let mut last;
    loop {
        last = h.call(&cookie, "GET", &format!("/sessions/{sid}"), None).await;
        if last.0 == 200 || t0.elapsed() > Duration::from_secs(60) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    println!("R3 L back after {:?}: http={} status={} attempts={} spawns={} body={}", t0.elapsed(), last.0, last.1["status"], last.1["attempts"].as_array().map_or(0, |a| a.len()), h.spawn_count(), if last.0 == 200 { Value::Null } else { last.1.clone() });
    assert_eq!((last.0, &last.1["status"], h.spawn_count()), (200, &json!("running"), 2));
    let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"), json!({"prompt": "z", "client_request_id": "req-r3-l1-0004"})).await;
    assert_eq!(s, 409, "{f}");
}

/// A: two follow-ups at the same instant, repeated.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_a1_two_simultaneous_followups_twelve_rounds() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions", json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-a1-0001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let path = format!("/sessions/{sid}/messages");
    for n in 0..12u64 {
        let one = |k: &str| json!({"prompt": OK1, "client_request_id": format!("req-r3-a1-{k}{n:04}")});
        let (a, b) = tokio::join!(post(&h, &cookie, &path, one("a")), post(&h, &cookie, &path, one("b")));
        let mut codes = [a.0, b.0];
        codes.sort();
        assert_eq!(codes, [201, 409], "round {n}: {a:?} {b:?}");
        let done = h.wait_session(&cookie, &sid, "completed", 30).await;
        assert_eq!((done["attempts"].as_array().unwrap().len() as u64, h.spawn_count()), (n + 2, n + 2));
    }
    println!("R3 A1 rounds=12 spawns={}", h.spawn_count());
}

/// The browser goes away right after it sent the instruction (tab closed, network lost).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_m1_browser_disconnects_during_dispatch() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let mut seen = Vec::new();
    for (i, ms) in [0u64, 5, 15, 30, 45, 60, 80, 120].into_iter().enumerate() {
        let before = h.spawn_count();
        let body = json!({"workspace_id": wid, "prompt": OK1, "client_request_id": format!("req-r3-m1-{i:04}")});
        let text = body.to_string();
        let host = format!("127.0.0.1:{}", h.port);
        let req = format!("POST /sessions HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\nx-ahq-csrf: 1\r\ncookie: ahq_session={cookie}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{text}", text.len());
        let mut c = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
        c.write_all(req.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(ms)).await;
        drop(c);
        tokio::time::sleep(Duration::from_secs(6)).await;
        // what the session list says when nobody opens the session
        let (_, l) = h.call(&cookie, "GET", "/sessions", None).await;
        let crid = format!("req-r3-m1-{i:04}");
        let j = journal(&h).await;
        let mut listed = "not registered".to_string();
        for s in l["sessions"].as_array().unwrap() {
            let a = j.list_attempts(s["id"].as_str().unwrap()).await.unwrap();
            if a[0].client_request_id == crid {
                listed = format!("{}/{}", s["status"].as_str().unwrap(), a[0].phase);
            }
        }
        let unattended = h.spawn_count() - before;
        let (s, v) = post(&h, &cookie, "/sessions", body).await;
        assert!([200, 201].contains(&s), "{v}");
        h.wait_session(&cookie, v["id"].as_str().unwrap(), "completed", 40).await;
        assert_eq!(h.spawn_count() - before, 1, "one request, one process");
        seen.push(format!("{ms}ms: list={listed} spawned={unattended}"));
    }
    println!("R3 M1 {seen:#?}");
}

fn ppid_sid(pid: i32) -> String {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let f: Vec<&str> = s.rsplit(')').next().unwrap_or("").split_whitespace().collect();
    format!("ppid={} session={}", f.get(1).unwrap_or(&"?"), f.get(3).unwrap_or(&"?"))
}

/// J: a background process started two seconds before the end, whose starting shell is gone.
async fn orphaned_background_process(cancel: bool) {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let prompt = if cancel { "DAEMON HOLD" } else { "DAEMON then finish" };
    let (_, v) = post(&h, &cookie, "/sessions", json!({"workspace_id": wid, "prompt": prompt, "client_request_id": "req-r3-orph-01"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while heartbeat_len(&h) == 0 || !view(&h, &cookie, &sid).await["native_session_id"].is_string() {
        assert!(t0.elapsed() < Duration::from_secs(40));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let tool = ws_pid(&h, "tool.pid").unwrap();
    let place = ppid_sid(tool);
    let v = if cancel {
        tokio::time::sleep(Duration::from_secs(3)).await;
        post(&h, &cookie, &format!("/sessions/{sid}/cancel"), json!({})).await.1
    } else {
        tokio::time::sleep(Duration::from_secs(6)).await;
        view(&h, &cookie, &sid).await
    };
    let alive = pid_alive(tool);
    println!("R3 J cancel={cancel} {place} tool_alive_after={alive} status={} cancellation={} blocked={} report={}", v["status"], v["cancellation"], v["identity"]["new_execution_blocked"], v["attempts"][0]["report"]);
    unsafe { libc::kill(tool, libc::SIGKILL) };
    assert!(!alive || v["identity"]["new_execution_blocked"] == json!(true), "reported clean while a process of the attempt is alive");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_j1_cancel_with_orphaned_background_process() {
    orphaned_background_process(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_j2_completion_with_orphaned_background_process() {
    orphaned_background_process(false).await;
}

/// I/F: the Executor hangs longer than the "never dispatched" window while spawn requests are already
/// in its queue; when it wakes up, nothing may be called "never ran" if it does run.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_j3_executor_hangs_past_the_grace_window() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let pid = h.executor.as_ref().unwrap().id().unwrap() as i32;
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    for i in 0..12 {
        let text = json!({"workspace_id": wid, "prompt": "HOLD x", "client_request_id": format!("req-r3-j3-{i:04}")}).to_string();
        let host = format!("127.0.0.1:{}", h.port);
        let req = format!("POST /sessions HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\nx-ahq-csrf: 1\r\ncookie: ahq_session={cookie}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{text}", text.len());
        let mut c = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
        c.write_all(req.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        drop(c); // the browser gives up: the handler and its in-memory dispatch lock are gone
    }
    tokio::time::sleep(Duration::from_secs(33)).await;
    let j = journal(&h).await;
    let open = j.list_open_attempts().await.unwrap();
    let ids: Vec<String> = open.iter().map(|a| a.sid.clone()).collect();
    let phases: Vec<String> = open.iter().map(|a| a.phase.clone()).collect();
    let gets = async { futures_util::future::join_all(ids.iter().map(|sid| view(&h, &cookie, sid))).await };
    let wake = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        unsafe { libc::kill(pid, libc::SIGCONT) };
    };
    let (views, ()) = tokio::join!(gets, wake);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut end = Vec::new();
    for sid in &ids {
        end.push(view(&h, &cookie, sid).await["attempts"][0]["phase"].as_str().unwrap().to_string());
    }
    println!("R3 J3 queued={} before={phases:?} first_view={:?} end={end:?} spawns={}", ids.len(), views.iter().map(|v| v["attempts"][0]["phase"].clone()).collect::<Vec<_>>(), h.spawn_count());
    let failed = end.iter().filter(|p| *p == "FAILED").count() as u64;
    assert_eq!(h.spawn_count() + failed, ids.len() as u64, "an attempt was called never-ran although it was spawned");
}

/// A reader polls while follow-ups are opened: does one answer ever say "completed" about a session
/// whose newest attempt has just started?
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_n1_session_view_is_one_snapshot() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions", json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-n1-0001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let (mut torn, mut reads) = (Vec::new(), 0);
    for n in 0..8u64 {
        let path = format!("/sessions/{sid}/messages");
        let open = post(&h, &cookie, &path, json!({"prompt": OK1, "client_request_id": format!("req-r3-n1-f{n:04}")}));
        let one = || async {
            let mut seen = Vec::new();
            for _ in 0..40 {
                let v = view(&h, &cookie, &sid).await;
                let last = v["attempts"].as_array().unwrap().last().unwrap().clone();
                if v["status"] == json!("completed") && last["terminal"] == json!(false) {
                    seen.push(format!("status={} attempt {} {} rev={}", v["status"], last["attempt_no"], last["phase"], v["registry_rev"]));
                }
            }
            seen
        };
        let poll = futures_util::future::join_all((0..10).map(|_| one()));
        let ((s, f), seen) = tokio::join!(open, poll);
        assert_eq!(s, 201, "{f}");
        reads += 400;
        torn.extend(seen.into_iter().flatten());
        let t0 = Instant::now();
        while view(&h, &cookie, &sid).await["attempts"].as_array().unwrap().last().unwrap()["terminal"] != json!(true) {
            assert!(t0.elapsed() < Duration::from_secs(30));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    println!("R3 N1 reads={reads} torn={} {torn:#?}", torn.len());
    assert!(torn.is_empty(), "one answer mixes two registry revisions");
}
