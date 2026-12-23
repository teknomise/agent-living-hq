
// ============================================================================================
// AHQ-E04-B1-R3 independent review test: a database written by the REAL E03 binaries (commit
// cddcec1), opened by the binaries under review.
// ============================================================================================

async fn post(h: &Harness, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    h.call(cookie, "POST", path, Some(&body)).await
}

async fn dump(h: &Harness, table: &str) -> Vec<Value> {
    let c = surrealdb::Surreal::<surrealdb::engine::any::Any>::init();
    c.connect(format!("ws://127.0.0.1:{}", h.surreal_port)).await.unwrap();
    c.signin(surrealdb::opt::auth::Root { username: "root".to_string(), password: "e03-synthetic-pass".to_string() }).await.unwrap();
    c.use_ns("e03ns").use_db("e03").await.unwrap();
    let mut r = c.query(format!("SELECT * FROM {table};")).await.unwrap();
    let v: surrealdb::types::Value = r.take(0).unwrap();
    let Value::Array(a) = v.into_json_value() else { panic!("rows") };
    a
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_h1_real_e03_database_is_upgraded() {
    OLD.store(true, Ordering::SeqCst);
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let w1 = h.register_workspace(&cookie, "e03-ws").await;
    let w2 = h.register_workspace(&cookie, "other-ws").await;
    let mk = |w: &str, p: &str, r: &str| json!({"workspace_id": w, "prompt": p, "client_request_id": r, "task": {"scope": "s", "acceptance": "a"}});
    let first = mk(&w1, "Create OLD.txt containing exactly OLD_OK. Do not modify any other file.", "req-r3-old-0001");
    let (s, v) = post(&h, &cookie, "/sessions", first.clone()).await;
    assert_eq!(s, 201, "{v}");
    let done = v["id"].as_str().unwrap().to_string();
    let old_view = h.wait_session(&cookie, &done, "completed", 40).await;
    // stopped cleanly
    let (_, v) = post(&h, &cookie, "/sessions", mk(&w1, "HOLD a", "req-r3-old-0002")).await;
    let cancelled = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &cancelled, "running", 30).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (s, v) = post(&h, &cookie, &format!("/sessions/{cancelled}/cancel"), json!({})).await;
    assert_eq!(s, 200, "{v}");
    // still running when E03 goes away
    let (_, v) = post(&h, &cookie, "/sessions", mk(&w2, "HOLD b", "req-r3-old-0003")).await;
    let live = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &live, "running", 30).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let spawns = h.spawn_count();
    let before = (dump(&h, "agent_session").await, dump(&h, "execution_attempt").await);
    for c in [h.server.take(), h.executor.take()].into_iter().flatten() {
        let mut c = c;
        c.kill().await.unwrap();
    }
    OLD.store(false, Ordering::SeqCst);
    h.spawn_server().await;
    h.spawn_executor().await;
    let cookie = h.login().await;
    let after = (dump(&h, "agent_session").await, dump(&h, "execution_attempt").await);
    // every column E03 wrote is still there; only live state columns of the live session may move
    let mut changed = Vec::new();
    for (b, a, key) in [(&before.0, &after.0, "sid"), (&before.1, &after.1, "attempt_id")] {
        assert_eq!(b.len(), a.len());
        for row in b {
            let new = a.iter().find(|x| x[key] == row[key]).expect("row kept");
            for (k, v) in row.as_object().unwrap() {
                if &new[k] != v {
                    changed.push(format!("{}.{k}: {v} -> {}", row[key], new[k]));
                }
            }
        }
    }
    println!("R3 H1 columns changed by the upgrade: {changed:#?}");
    assert!(changed.iter().all(|c| c.contains(&live)), "only the live session may move");
    // the old session reads the same, continues, and its request id still stands for it
    let (_, v) = h.call(&cookie, "GET", &format!("/sessions/{done}"), None).await;
    for k in ["native_session_id", "status", "title", "workspace_id"] {
        assert_eq!(v[k], old_view[k], "{k}");
    }
    assert_eq!(v["attempts"][0]["output"], old_view["attempts"][0]["output"]);
    let (s, r) = post(&h, &cookie, "/sessions", first).await;
    assert_eq!((s, &r["id"], h.spawn_count()), (200, &json!(done), spawns));
    let (s, r) = post(&h, &cookie, "/sessions", mk(&w2, "Create OLD.txt containing exactly OLD_OK. Do not modify any other file.", "req-r3-old-0001")).await;
    assert_eq!(s, 409, "{r}");
    let (s, r) = post(&h, &cookie, &format!("/sessions/{done}/messages"), json!({"prompt": "Create NEW.txt containing exactly NEW_OK.", "client_request_id": "req-r3-new-0001"})).await;
    assert_eq!(s, 201, "{r}");
    let v = h.wait_session(&cookie, &done, "completed", 30).await;
    assert_eq!((&v["native_session_id"], v["attempts"].as_array().unwrap().len()), (&old_view["native_session_id"], 2));
    // the attempt that was running stays blocked, also after another restart
    for round in 0..2 {
        let (_, v) = h.call(&cookie, "GET", &format!("/sessions/{live}"), None).await;
        let (s, f) = post(&h, &cookie, &format!("/sessions/{live}/messages"), json!({"prompt": "x", "client_request_id": format!("req-r3-live-{round:04}")})).await;
        println!("R3 H1 live round {round}: status={} instance={} follow-up={s} {}", v["status"], v["attempts"][0]["executor_instance_id"], f["error_code"]);
        assert_eq!(s, 409);
        h.restart_server_sigkill().await;
    }
    assert_eq!(h.spawn_count(), spawns + 1);
    println!("R3 H1 sessions={} attempts={} old states kept", before.0.len(), before.1.len());
}
