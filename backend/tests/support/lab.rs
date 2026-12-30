// A running stack with one login and one workspace, for tests of whole lifecycles.

const HOLD: &str = "HOLD please";
const ONE: &str = "Create ONE.txt containing exactly ONE_OK.";
const ASK: &str = "ASK Create ASKED.txt containing exactly ASKED_OK.";

struct Lab {
    h: Harness,
    cookie: String,
    wid: String,
}

/// As in production: one native execution at a time. The heartbeat is fast.
async fn lab() -> Lab {
    lab_with(&[]).await
}

/// The same with settings of the Executor.
async fn lab_with(env: &[(&'static str, &str)]) -> Lab {
    let mut h = Harness::start_with("server").await;
    h.executor_env = env.iter().map(|(k, v)| (*k, v.to_string())).collect();
    let mut child = h.executor.take().unwrap();
    let _ = child.kill().await;
    h.server_env = vec![
        ("AHQ_EXECUTOR_HEARTBEAT_MS", "500".into()),
        ("AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS", "700".into()),
        ("AHQ_EXECUTOR_QUERY_TIMEOUT_MS", "2000".into()),
        ("AHQ_QUEUE_BACKOFF_MS", "500".into()),
    ];
    h.restart_server_sigkill().await;
    h.spawn_executor().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    Lab { h, cookie, wid }
}

fn code(v: &Value) -> &str {
    v["error_code"].as_str().unwrap_or("")
}

/// Accepted, and waiting for `reasons` (E04.03). Returns the session.
fn waits(answer: &(u16, Value), reasons: &[&str]) -> String {
    let (s, v) = answer;
    assert!([200, 202].contains(s), "{s} {v}");
    assert_eq!(v["status"], "queued", "{v}");
    assert_eq!(why(v), reasons, "{v}");
    assert_eq!(v["queue"]["reason"], reasons[0], "{v}");
    v["id"].as_str().unwrap().to_string()
}

fn why(v: &Value) -> Vec<&str> {
    let all = v["queue"]["reasons"].as_array();
    all.into_iter()
        .flatten()
        .map(|r| r["code"].as_str().unwrap())
        .collect()
}

async fn until<T, F: std::future::Future<Output = Option<T>>>(
    what: &str,
    secs: u64,
    mut f: impl FnMut() -> F,
) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f().await {
            return v;
        }
        assert!(t0.elapsed() < Duration::from_secs(secs), "timeout: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

impl Lab {
    /// Another directory in the root, registered.
    async fn workspace(&self, name: &str) -> String {
        std::fs::create_dir_all(self.h.workspace_root.join(name)).unwrap();
        self.h.register_workspace(&self.cookie, name).await
    }

    async fn completed(&self, sid: &str) -> Value {
        self.h.wait_session(&self.cookie, sid, "completed", 40).await
    }

    /// Wait until the entry waits for exactly this.
    async fn waits_for(&self, sid: &str, reasons: &[&str]) -> Value {
        until("the reason in the queue", 20, || async {
            let v = self.get(sid).await;
            (v["status"] == "queued" && why(&v) == reasons).then_some(v)
        })
        .await
    }

    async fn try_create(&self, wid: &str, prompt: &str, crid: &str) -> (u16, Value) {
        let b = json!({"workspace_id": wid, "prompt": prompt, "client_request_id": crid});
        self.h
            .call(&self.cookie, "POST", "/sessions", Some(&b))
            .await
    }

    async fn create(&self, prompt: &str, crid: &str) -> String {
        let (s, v) = self.try_create(&self.wid, prompt, crid).await;
        assert_eq!(s, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn get(&self, sid: &str) -> Value {
        let path = format!("/sessions/{sid}");
        let (s, v) = self.h.call(&self.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{v}");
        v
    }

    async fn post(&self, sid: &str, path: &str, b: Value) -> (u16, Value) {
        let path = format!("/sessions/{sid}/{path}");
        self.h.call(&self.cookie, "POST", &path, Some(&b)).await
    }

    async fn say(&self, sid: &str, prompt: &str, crid: &str) -> (u16, Value) {
        let b = json!({"prompt": prompt, "client_request_id": crid});
        self.post(sid, "messages", b).await
    }

    /// Wait until the `lifecycle` object satisfies `ok`; returns the whole session.
    async fn see(&self, sid: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let t0 = Instant::now();
        loop {
            let v = self.get(sid).await;
            if ok(&v["lifecycle"]) {
                return v;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "timeout: {what}: {} {}",
                v["status"],
                v["lifecycle"]
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn running(&self, sid: &str) -> Value {
        self.see(sid, "running", |l| l["runtime_state"] == "running")
            .await
    }

    async fn executor(&self) -> Value {
        let (s, v) = self
            .h
            .call(&self.cookie, "GET", "/executor/status", None)
            .await;
        assert_eq!(s, 200, "{v}");
        v
    }

    async fn link(&self, want: &str) -> Value {
        until(want, 20, || async {
            let v = self.executor().await;
            (v["state"] == want).then_some(v)
        })
        .await
    }

    async fn pid(&self, ws: &str, name: &str) -> i32 {
        let path = self.h.workspace_root.join(ws).join(name);
        until(name, 20, || async {
            std::fs::read_to_string(&path).ok()?.trim().parse().ok()
        })
        .await
    }

    async fn claimed(&self, sid: &str) -> bool {
        let j = r2a_journal(&self.h).await;
        j.active_claim(sid).await.unwrap().is_some()
    }

    fn signal(&self, sig: i32) {
        let pid = self.h.executor.as_ref().unwrap().id().unwrap() as i32;
        assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
    }

    async fn kill_executor(&mut self) {
        if let Some(mut child) = self.h.executor.take() {
            let _ = child.kill().await;
        }
    }

    /// Not ended, by any account, and nothing new can start in this session.
    async fn still_held(&self, sid: &str) {
        let v = self.get(sid).await;
        assert!(
            !["completed", "failed", "cancelled"].contains(&v["status"].as_str().unwrap()),
            "{v}"
        );
        assert_ne!(v["lifecycle"]["runtime_state"], "ended", "{v}");
        assert_eq!(v["identity"]["new_execution_blocked"], true, "{v}");
        assert!(self.claimed(sid).await, "claim released");
        let spawns = self.h.spawn_count();
        let crid = format!("req-held-{}", agent_hq_backend::events::now_ms());
        let (s, a) = self.say(sid, ONE, &crid).await;
        assert_eq!(s, 409, "{a}");
        assert_eq!(self.h.spawn_count(), spawns);
    }
}

fn kill(pid: i32) {
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

async fn gone(pid: i32) {
    until("process gone", 20, || async {
        (!pid_alive(pid)).then_some(())
    })
    .await;
}

async fn count_rows(h: &Harness, table: &str) -> i64 {
    let q = format!("RETURN array::len(SELECT id FROM {table});");
    let n: Option<i64> = ask_db(h, &q).await.take(0).unwrap();
    n.unwrap()
}

async fn ask_db(h: &Harness, q: &str) -> surrealdb::IndexedResults {
    let c = surrealdb::Surreal::<surrealdb::engine::any::Any>::init();
    let url = format!("ws://127.0.0.1:{}", h.surreal_port);
    c.connect(url).await.unwrap();
    c.signin(surrealdb::opt::auth::Root {
        username: "root".to_string(),
        password: "e03-synthetic-pass".to_string(),
    })
    .await
    .unwrap();
    c.use_ns("e03ns").use_db("e03").await.unwrap();
    c.query(q).await.unwrap()
}

fn prompts(h: &Harness) -> usize {
    let started = |l: &&str| l.starts_with("prompt ");
    oc_log(h).lines().filter(started).count()
}

impl Lab {
    fn file_exists(&self, name: &str) -> bool {
        self.h.workspace_root.join("e03-ws").join(name).exists()
    }
}
