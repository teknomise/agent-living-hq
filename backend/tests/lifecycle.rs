//! AHQ-E04.02: lifecycle of the runtime and of the Executor, over HTTP with real processes
//! (SurrealDB, Executor, Control Plane) and a fake runtime. T-numbers are those of the work order.
//! "Alive" and "gone" are read from `/proc`, not from the answers that are under test.

#![allow(dead_code)]
include!("support/session_harness.rs");

use agent_hq_backend::session_store::NewSession;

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
    let mut h = Harness::start_with("server").await;
    h.executor_env.clear();
    let mut child = h.executor.take().unwrap();
    let _ = child.kill().await;
    h.server_env = vec![
        ("AHQ_EXECUTOR_HEARTBEAT_MS", "500".into()),
        ("AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS", "700".into()),
        ("AHQ_EXECUTOR_QUERY_TIMEOUT_MS", "2000".into()),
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
        let mut child = self.h.executor.take().unwrap();
        let _ = child.kill().await;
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
    let q = format!("RETURN array::len(SELECT id FROM {table});");
    let n: Option<i64> = c.query(q).await.unwrap().take(0).unwrap();
    n.unwrap()
}

fn prompts(h: &Harness) -> usize {
    let started = |l: &&str| l.starts_with("prompt ");
    oc_log(h).lines().filter(started).count()
}

/// T01: start, wait for a person, run, end; every step can be seen, and the end is proven. Then the
/// Executor itself is shut down while something runs: the runtime is ended with it, that end is
/// kept, and the next Executor hands it on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_start_and_shutdown() {
    let mut lab = lab().await;
    let sid = lab.create(ASK, "req-l01-0001").await;
    let v = lab
        .see(&sid, "a question", |l| {
            l["runtime_state"] == "waiting_permission"
        })
        .await;
    let l = &v["lifecycle"];
    assert_eq!(l["runtime_liveness"], "alive");
    assert_eq!(l["executor"]["state"], "responsive");
    assert_eq!(l["freshness"], "fresh");
    assert_eq!(l["termination"]["state"], "not_requested");
    assert_eq!(l["containment"]["level"], "DEGRADED", "{l}");
    assert_eq!(l["actions"]["stop"]["available"], true);
    assert_eq!(l["actions"]["answer_permission"]["available"], true);
    assert_eq!(l["actions"]["send_message"]["reason"], "NOT_ENDED");
    let rid = v["pending_permissions"][0]["id"].as_str().unwrap();
    let path = format!("permissions/{rid}/reply");
    let (s, a) = lab.post(&sid, &path, json!({"decision": "once"})).await;
    assert_eq!(s, 200, "{a}");
    let v = lab
        .see(&sid, "the end", |l| l["runtime_state"] == "ended")
        .await;
    assert_eq!(v["status"], "completed");
    let l = &v["lifecycle"];
    assert_eq!(l["runtime_liveness"], "stopped");
    assert_eq!(l["termination"]["state"], "verified");
    assert_eq!(l["failure"], Value::Null);
    assert_eq!(l["actions"]["send_message"]["available"], true);
    gone(lab.pid("e03-ws", "fake-server.pid").await).await;

    let (s, v) = lab.say(&sid, "HOLD TOOL DETACH", "req-l01-0002").await;
    assert_eq!(s, 201, "{v}");
    lab.running(&sid).await;
    let (server, tool) = (
        lab.pid("e03-ws", "fake-server.pid").await,
        lab.pid("e03-ws", "tool.pid").await,
    );
    // The tool left the session, so its end cannot be brought about: that is kept as it is.
    kill(tool);
    let t0 = Instant::now();
    lab.signal(libc::SIGTERM);
    let mut child = lab.h.executor.take().unwrap();
    let status = tokio::time::timeout(Duration::from_secs(45), child.wait())
        .await
        .expect("bounded")
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());
    assert!(!pid_alive(server), "ended with its Executor");
    lab.h.spawn_executor().await;
    let v = lab.h.wait_session(&lab.cookie, &sid, "cancelled", 30).await;
    assert_eq!(v["lifecycle"]["failure"]["code"], "EXECUTOR_SHUTDOWN");
    assert_eq!(v["lifecycle"]["termination"]["state"], "verified");
    assert!(!lab.claimed(&sid).await);
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (2, 2));
}

/// T02: the runtime is killed while a tool of it works. The tool is ended too, and only then the
/// attempt ends, as a crash. The session can go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t02_a_crash_with_a_tool_at_work() {
    let lab = lab().await;
    let sid = lab.create("HOLD TOOL", "req-l02-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    kill(lab.pid("e03-ws", "fake-server.pid").await);
    let v = lab.h.wait_session(&lab.cookie, &sid, "failed", 30).await;
    assert!(!pid_alive(tool), "the tool outlived the attempt");
    let l = &v["lifecycle"];
    assert_eq!(l["failure"]["code"], "RUNTIME_CRASHED", "{l}");
    assert_eq!(l["termination"]["state"], "verified");
    let (s, v) = lab.say(&sid, ONE, "req-l02-0002").await;
    assert_eq!(s, 201, "{v}");
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
}

/// T03 + T04 + T09 + T17: the Executor is killed while a runtime with a detached tool works.
/// Nothing is concluded from that; another session that ended stays as it was. A new Executor is
/// not taken for the old one: it reports what is left, signals nothing, starts nothing again, and
/// nothing native starts beside what is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_t04_t17_an_executor_that_dies_and_its_successor() {
    let mut lab = lab().await;
    let done = lab.create(ONE, "req-l03-0001").await;
    lab.h
        .wait_session(&lab.cookie, &done, "completed", 30)
        .await;
    let sid = lab.create("HOLD TOOL DETACH", "req-l03-0002").await;
    let v = lab.running(&sid).await;
    let first = v["lifecycle"]["executor"]["instance_id"].clone();
    let tool = lab.pid("e03-ws", "tool.pid").await;

    lab.kill_executor().await;
    let v = lab
        .see(&sid, "disconnected", |l| {
            l["executor"]["state"] == "disconnected"
                && l["failure"]["code"] == "EXECUTOR_DISCONNECTED"
        })
        .await;
    let l = &v["lifecycle"];
    assert_eq!(l["runtime_liveness"], "unverifiable");
    assert_eq!(l["actions"]["stop"]["reason"], "EXECUTOR_DISCONNECTED");
    assert_eq!(v["connection_state"], "unreachable");
    let kept = r2a_journal(&lab.h).await.list_attempts(&sid).await.unwrap();
    assert!(kept[0].disturbance_json.contains("EXECUTOR_DISCONNECTED"));
    lab.still_held(&sid).await;

    lab.h.spawn_executor().await;
    let v = lab
        .see(&sid, "replaced", |l| {
            l["failure"]["code"] == "EXECUTOR_REPLACED"
        })
        .await;
    let l = &v["lifecycle"];
    assert_ne!(l["executor"]["instance_id"], first);
    assert_eq!(l["executor"]["replaced_since_start"], true);
    // (Its tool also has a short-lived child at times.)
    let left = l["survivors"].as_array().unwrap();
    assert!(left.contains(&json!(tool)), "{l}");
    lab.see(&sid, "the means of the new one", |l| {
        l["containment"]["level"] == "DEGRADED"
    })
    .await;
    assert_eq!(v["attempts"][0]["executor_instance_id"], first);
    assert_eq!(l["actions"]["stop"]["reason"], "RUNTIME_NOT_OWNED");
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_NOT_OWNED"), "{v}");
    assert!(pid_alive(tool), "signalled without proof of ownership");
    lab.still_held(&sid).await;
    let (s, v) = lab
        .try_create(&lab.wid, "HOLD TOOL DETACH", "req-l03-0002")
        .await;
    assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    let (s, v) = lab.say(&done, ONE, "req-l03-0003").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    assert_eq!(v["owner"], "earlier_executor");
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (2, 2));

    // Once nothing is left the host is free again. The attempt is not: nobody saw it end.
    kill(tool);
    gone(tool).await;
    let (s, v) = lab.say(&done, ONE, "req-l03-0004").await;
    assert_eq!(s, 201, "{v}");
    lab.h
        .wait_session(&lab.cookie, &done, "completed", 30)
        .await;
    lab.still_held(&sid).await;
    let v = lab.get(&sid).await;
    assert_eq!(v["lifecycle"]["runtime_liveness"], "unverifiable");
}

/// T05: the Control Plane restarts; the runtime does not notice, is found again, and can be stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_a_control_plane_restart_leaves_the_runtime_alone() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-l05-0001").await;
    lab.running(&sid).await;
    let server = lab.pid("e03-ws", "fake-server.pid").await;
    lab.h.restart_server_sigkill().await;
    let v = lab.running(&sid).await;
    assert_eq!(v["lifecycle"]["runtime_liveness"], "alive");
    assert_eq!(v["lifecycle"]["failure"], Value::Null);
    assert!(pid_alive(server));
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    assert!(!pid_alive(server));
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
}

/// T06 + T07: the Executor hangs. That is told apart from "not there", nothing is concluded and
/// nobody waits long; when it goes on, so does everything else, by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t07_an_executor_that_hangs_and_comes_back() {
    let lab = lab().await;
    let sid = lab.create(ASK, "req-l06-0001").await;
    let v = lab
        .see(&sid, "a question", |l| {
            l["runtime_state"] == "waiting_permission"
        })
        .await;
    let rid = v["pending_permissions"][0]["id"].as_str().unwrap();
    let beat = lab.executor().await["last_heartbeat_ms"].as_u64().unwrap();
    lab.signal(libc::SIGSTOP);
    let e = lab.link("unresponsive").await;
    assert!(e["last_heartbeat_ms"].as_u64().unwrap() >= beat);
    let v = lab
        .see(&sid, "the reason", |l| {
            l["failure"]["code"] == "EXECUTOR_UNRESPONSIVE"
        })
        .await;
    assert_eq!(v["lifecycle"]["runtime_liveness"], "unverifiable");
    let t0 = Instant::now();
    lab.get(&sid).await;
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
    // Asked at a steady pace, not in a storm.
    let before = lab.executor().await["failures"].as_u64().unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let after = lab.executor().await["failures"].as_u64().unwrap();
    assert!((1..=12).contains(&(after - before)), "{before} -> {after}");

    lab.signal(libc::SIGCONT);
    lab.link("responsive").await;
    let v = lab
        .see(&sid, "observed again", |l| {
            l["runtime_state"] == "waiting_permission" && l["failure"].is_null()
        })
        .await;
    assert_eq!(v["lifecycle"]["executor"]["replaced_since_start"], false);
    let kept = r2a_journal(&lab.h).await.list_attempts(&sid).await.unwrap();
    let past: Value = serde_json::from_str(&kept[0].disturbance_json).unwrap();
    assert!(past["cleared_ms"].is_u64(), "it stays on record: {past}");
    let path = format!("permissions/{rid}/reply");
    let (s, a) = lab.post(&sid, &path, json!({"decision": "once"})).await;
    assert_eq!(s, 200, "{a}");
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
}

/// T08: an end that an earlier Executor generation recorded for another binding is not accepted for
/// this attempt, and an old instance cannot speak about a newer attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_what_an_old_generation_says_changes_nothing() {
    use agent_hq_backend::session_state::{AttemptPhase, RegistryError};
    use agent_hq_backend::session_store::{AttemptReport, Observation, Reporter};
    let mut lab = lab().await;
    let sid = lab.create(ONE, "req-l08-0001").await;
    let v = lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
    let old = v["attempts"][0].clone();
    let text = |k: &str| old[k].as_str().unwrap().to_string();
    lab.kill_executor().await;
    lab.h.spawn_executor().await;
    let (s, v) = lab.say(&sid, HOLD, "req-l08-0002").await;
    assert_eq!(s, 201, "{v}");
    let v = lab.running(&sid).await;
    let now = v["attempts"][1].clone();
    assert_ne!(now["executor_instance_id"], old["executor_instance_id"]);

    let j = r2a_journal(&lab.h).await;
    let (exec, instance) = (text("executor_session_id"), text("executor_instance_id"));
    let own = now["executor_session_id"].as_str().unwrap();
    for session in [exec.as_str(), own] {
        let late = AttemptReport {
            attempt_id: now["attempt_id"].as_str().unwrap(),
            to: AttemptPhase::Unknown,
            reporter: Some(Reporter {
                executor_session_id: session,
                instance_id: &instance,
                spawn_instance_id: &instance,
            }),
            basis_rev: None,
            native_session_id: "",
            model: "",
            last_seq: 0,
            output: "",
            output_truncated: false,
            exit_json: "",
            report_json: "",
            evidence: None,
            obs: Observation::Executor,
        };
        let refused = j.apply_report(&late).await;
        assert!(
            matches!(refused, Err(RegistryError::StaleReport(_))),
            "{refused:?}"
        );
    }
    let after = lab.get(&sid).await;
    assert_eq!(after["attempts"][0]["phase"], "COMPLETED");
    assert_eq!(after["attempts"][1]["phase"], "RUNNING");

    // The runtime is ended with its Executor, properly; but the attempt is bound to another one.
    r2b_sql(
        &lab.h,
        "UPDATE execution_attempt SET executor_instance_id='exi-other' WHERE attempt_no=2;",
    )
    .await;
    lab.signal(libc::SIGTERM);
    let _ = lab.h.executor.take().unwrap().wait().await;
    lab.h.spawn_executor().await;
    lab.see(&sid, "refused", |l| l["runtime_state"] == "unverified")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    lab.still_held(&sid).await;
}

/// T10 + T15: a tool in the background whose parent is gone, outside the session of the runtime. It
/// is found and it is not signalled; so the stop is reported as unverified and the claim stays,
/// until the tool is gone and the stop is repeated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_t15_an_orphan_keeps_the_stop_unverified() {
    let lab = lab().await;
    let sid = lab.create("HOLD DAEMON", "req-l10-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["cancellation"]["stop_verified"], false, "{v}");
    let v = lab
        .see(&sid, "the reason", |l| {
            l["failure"]["code"] == "STOP_NOT_VERIFIED"
        })
        .await;
    let l = &v["lifecycle"];
    assert_eq!(l["termination"]["state"], "unverified");
    assert_eq!(l["runtime_state"], "unverified");
    assert_eq!(l["actions"]["stop"]["available"], true, "again");
    assert!(pid_alive(tool));
    lab.still_held(&sid).await;
    let other = lab.h.register_workspace(&lab.cookie, "other-ws").await;
    let (s, v) = lab.try_create(&other, ONE, "req-l10-0002").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");

    // When it is gone, others need not wait for this session's owner; the verdict on this session
    // still does.
    kill(tool);
    gone(tool).await;
    until("room for others", 10, || async {
        (lab.try_create(&other, ONE, "req-l10-0002").await.0 == 201).then_some(())
    })
    .await;
    lab.still_held(&sid).await;
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    assert_eq!(v["lifecycle"]["termination"]["state"], "verified");
    assert!(!lab.claimed(&sid).await);
}

/// A start that was cut off before it reached the ledger: its process is found by its mark alone and
/// keeps other native work out, also under a new Executor, until it is gone. The mark of another
/// installation on the same host does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_process_nobody_recorded_still_keeps_others_out() {
    let lab = lab().await;
    let ledger = std::fs::read_to_string(lab.h.state_dir.join("ledger.jsonl")).unwrap();
    let id = ledger
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|l| l["ledger_id"].as_str().map(String::from))
        .unwrap();
    let marked = |token: String| {
        Command::new("sleep")
            .arg("60")
            .env("AHQ_EXECUTION_TOKEN", token)
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    };
    let _foreign = marked("led-other.exi-x.1-1-1".into());
    let mut left = marked(format!("{id}.exi-earlier.1-1-1"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-left-0001").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    assert_eq!(v["owner"], "earlier_executor");
    assert!(left.try_wait().unwrap().is_none(), "not signalled");
    let _ = left.kill().await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-left-0001").await;
    assert_eq!(s, 201, "{v}");
}

/// The same instruction given many times at once is one instruction, not "busy with itself".
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_repeated_instruction_is_not_refused_because_of_itself() {
    let lab = lab().await;
    let calls = (0..48u64).map(|n| {
        let lab = &lab;
        async move {
            tokio::time::sleep(Duration::from_millis(n * 2)).await;
            lab.try_create(&lab.wid, HOLD, "req-same-0001").await
        }
    });
    let answers = futures_util::future::join_all(calls).await;
    for (s, v) in &answers {
        assert!([200, 201].contains(s), "{s} {v}");
        assert_eq!(v["id"], answers[0].1["id"]);
    }
    assert_eq!(lab.h.spawn_count(), 1);
}

/// The same, with the order of events forced (g5): the instruction is looked up, not found, and then
/// waits for the Executor, which is held still. Meanwhile it is accepted through another request.
/// The Executor then says "busy": the answer is the accepted instruction, not a refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_instruction_accepted_meanwhile_is_answered_as_accepted() {
    let mut lab = lab().await;
    // A question that waits longer than the pause below. The heartbeat must not end it either.
    for (name, value) in &mut lab.h.server_env {
        if *name == "AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS" {
            *value = "10000".into();
        }
    }
    lab.h
        .server_env
        .push(("AHQ_EXECUTOR_QUERY_TIMEOUT_MS", "10000".into()));
    lab.h.restart_server_sigkill().await;
    let running = lab.create(HOLD, "req-g5-0001").await;
    lab.running(&running).await;
    let j = r2a_journal(&lab.h).await;
    lab.signal(libc::SIGSTOP);
    let prompt = "Say hello.";
    let ((s, v), ()) = tokio::join!(lab.try_create(&lab.wid, prompt, "req-g5-0002"), async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        j.register_session(&NewSession {
            sid: "ses-g5-twin",
            owner: "owner",
            client_request_id: "req-g5-0002",
            workspace_id: &lab.wid,
            workspace_name: "e03-ws",
            title: prompt,
            prompt,
            attempt_id: "ses-g5-twin-a1",
            command_id: "hq-ses-g5-twin-a1",
            work_context_json: "{}",
            scope: None,
            acceptance: None,
            profile_principal: "owner",
            profile_revision: 0,
        })
        .await
        .unwrap();
        lab.signal(libc::SIGCONT);
    });
    assert_eq!((s, &v["id"]), (200, &json!("ses-g5-twin")), "{v}");
    assert_eq!(lab.h.spawn_count(), 1);
}

/// "Busy" is said before anything is stored, and it only concerns new work: the running session is
/// answered and stopped as always.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn busy_leaves_nothing_behind_and_blocks_no_answer() {
    let lab = lab().await;
    let done = lab.create(ONE, "req-busy-0001").await;
    lab.h
        .wait_session(&lab.cookie, &done, "completed", 30)
        .await;
    let sid = lab.create(ASK, "req-busy-0002").await;
    let v = lab
        .see(&sid, "asking", |l| {
            l["runtime_state"] == "waiting_permission"
        })
        .await;
    let counts = || async {
        let mut rows = Vec::new();
        for table in [
            "agent_session",
            "execution_attempt",
            "session_active_attempt",
            "command_intent",
        ] {
            rows.push(count_rows(&lab.h, table).await);
        }
        let ledger = std::fs::read_to_string(lab.h.state_dir.join("ledger.jsonl")).unwrap();
        (rows, ledger.lines().count(), lab.h.spawn_count())
    };
    let before = counts().await;
    let (s, a) = lab.try_create(&lab.wid, ONE, "req-busy-0003").await;
    assert_eq!((s, code(&a)), (409, "RUNTIME_BUSY"), "{a}");
    let (s, a) = lab.say(&done, ONE, "req-busy-0004").await;
    assert_eq!((s, code(&a)), (409, "RUNTIME_BUSY"), "{a}");
    assert_eq!(counts().await, before);
    let (s, a) = lab.try_create(&lab.wid, ASK, "req-busy-0002").await;
    assert_eq!(
        (s, &a["id"]),
        (200, &json!(sid)),
        "a repetition is no new work: {a}"
    );

    let rid = v["pending_permissions"][0]["id"].as_str().unwrap();
    let (s, a) = lab
        .post(
            &sid,
            &format!("permissions/{rid}/reply"),
            json!({"decision": "once"}),
        )
        .await;
    assert_eq!(s, 200, "{a}");
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
    let sid = lab.create(HOLD, "req-busy-0005").await;
    lab.running(&sid).await;
    let (s, _) = lab.try_create(&lab.wid, ONE, "req-busy-0003").await;
    assert_eq!(s, 409);
    let (s, a) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, &a["status"]), (200, &json!("cancelled")), "{a}");
}

/// The Executor and its ledger are both lost while something runs. Nobody can tell any more what
/// became of it, so the registry keeps the slot: nothing native starts, in no session, also after a
/// restart of the Control Plane, and although no process is left. Recovery is E04.09.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_ledger_opens_no_slot() {
    let mut lab = lab().await;
    let other = lab.h.register_workspace(&lab.cookie, "other-ws").await;
    let sid = lab.create(HOLD, "req-lost-0001").await;
    let root = lab.running(&sid).await["attempts"][0]["executor_session_id"].clone();
    assert!(root.is_string());
    let hold = lab.pid("e03-ws", "fake-server.pid").await;
    lab.kill_executor().await;
    kill(hold);
    gone(hold).await;
    for f in std::fs::read_dir(&lab.h.state_dir).unwrap() {
        let f = f.unwrap();
        let name = f.file_name().into_string().unwrap();
        if name.starts_with("ledger") || name.starts_with("epoch") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    lab.h.spawn_executor().await;
    lab.link("responsive").await;
    for restarted in [false, true] {
        if restarted {
            lab.h.restart_server_sigkill().await;
            lab.link("responsive").await;
        }
        let (s, v) = lab.try_create(&other, ONE, "req-lost-0002").await;
        assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
        assert_eq!(v["owner"], "unresolved_execution");
        let v = lab.get(&sid).await;
        assert_eq!(v["lifecycle"]["failure"]["code"], "LEDGER_NOT_COMPARABLE");
        assert_eq!(v["lifecycle"]["runtime_state"], "unverified");
        lab.still_held(&sid).await;
    }
    assert_eq!(lab.h.spawn_count(), 1);
}

/// A stop that was not proven, and then the Executor is shut down: it sees it through and hands the
/// proof on. Without that the session could never be freed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unproven_stop_is_seen_through_at_shutdown() {
    let mut lab = lab().await;
    let sid = lab.create("HOLD DAEMON", "req-last-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let (_, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!(v["cancellation"]["stop_verified"], false, "{v}");
    kill(tool);
    gone(tool).await;
    lab.signal(libc::SIGTERM);
    let _ = lab.h.executor.take().unwrap().wait().await;
    lab.h.spawn_executor().await;
    lab.h.wait_session(&lab.cookie, &sid, "cancelled", 30).await;
    assert!(!lab.claimed(&sid).await);
}

/// T11: a runtime that listens ends within its grace period.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_a_graceful_stop() {
    let lab = lab().await;
    let sid = lab.create("HOLD TOOL", "req-l11-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    let end = &v["lifecycle"]["termination"];
    assert_eq!(
        *end,
        json!({"state": "verified", "forced": false, "ended_by": "cancel"})
    );
    assert!(!pid_alive(tool));
}

/// T12 + T13: a tool that ignores SIGTERM is killed when the grace period is over, in bounded time.
/// Meanwhile the stop can be watched, and does not look like a runtime or an Executor that hangs.
/// Five more stops, at the same time and afterwards, are that same stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t12_t13_a_forced_stop_asked_for_many_times() {
    let lab = lab().await;
    let sid = lab.create("HOLD TOOL STUBBORN", "req-l12-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let t0 = Instant::now();
    let stops = futures_util::future::join_all((0..5).map(|_| lab.post(&sid, "cancel", json!({}))));
    let watch = async {
        let v = lab
            .see(&sid, "stopping", |l| {
                l["termination"]["state"] == "in_progress"
            })
            .await;
        assert_eq!(v["lifecycle"]["executor"]["state"], "responsive");
        assert_eq!(
            v["lifecycle"]["actions"]["stop"]["reason"],
            "STOP_IN_PROGRESS"
        );
        assert_eq!(v["lifecycle"]["failure"], Value::Null);
    };
    let (answers, ()) = tokio::join!(stops, watch);
    for (s, v) in &answers {
        assert_eq!((*s, &v["status"]), (200, &json!("cancelled")), "{v}");
    }
    assert!(t0.elapsed() >= Duration::from_secs(2), "it had its grace");
    assert!(t0.elapsed() < Duration::from_secs(12), "{:?}", t0.elapsed());
    assert!(!pid_alive(tool));
    let v = lab.get(&sid).await;
    assert_eq!(v["lifecycle"]["termination"]["forced"], true);
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!((s, code(&v)), (409, "NOT_RUNNING"), "{v}");
    let (_, v) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!("/sessions/{sid}/commands"),
            None,
        )
        .await;
    let all = v["commands"].as_array().unwrap();
    let of_stop: Vec<_> = all.iter().filter(|c| c["type"] == "session.stop").collect();
    assert_eq!(of_stop.len(), 1, "{all:?}");
    assert_eq!(of_stop[0]["state"], "COMPLETED");
}

/// T14: stopping one execution leaves the processes of another alone. (Two at once only here, with
/// the switch for harmless runtimes.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t14_a_stop_reaches_only_its_own_attempt() {
    let mut lab = lab().await;
    lab.kill_executor().await;
    lab.h.executor_env = vec![("AHQ_UNSAFE_CONCURRENT_NATIVE", "1".into())];
    lab.h.spawn_executor().await;
    let other = lab.h.register_workspace(&lab.cookie, "other-ws").await;
    let a = lab.create("HOLD TOOL", "req-l14-0001").await;
    let (s, v) = lab
        .try_create(&other, "HOLD TOOL DETACH", "req-l14-0002")
        .await;
    assert_eq!(s, 201, "{v}");
    let b = v["id"].as_str().unwrap().to_string();
    lab.running(&a).await;
    lab.running(&b).await;
    let theirs = [
        lab.pid("other-ws", "fake-server.pid").await,
        lab.pid("other-ws", "tool.pid").await,
    ];
    let (s, v) = lab.post(&a, "cancel", json!({})).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    assert!(theirs.iter().all(|p| pid_alive(*p)));
    let v = lab.running(&b).await;
    assert_eq!(v["lifecycle"]["runtime_liveness"], "alive");
    // A stop meant for an earlier attempt does not reach the present one.
    let stale = json!({"attempt_id": format!("{b}-a0")});
    let (s, v) = lab.post(&b, "cancel", stale).await;
    assert_eq!((s, code(&v)), (409, "STALE_COMMAND"), "{v}");
    assert!(theirs.iter().all(|p| pid_alive(*p)));
}

/// T16: the Executor dies between taking a stop and answering it. Whether it worked is unknown and
/// is called that; nothing is sent again, nothing is released.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t16_an_executor_lost_after_it_took_a_command() {
    let mut lab = lab().await;
    let sid = lab.create("HOLD TOOL STUBBORN", "req-l16-0001").await;
    lab.running(&sid).await;
    let executor = lab.h.executor.as_ref().unwrap().id().unwrap() as i32;
    let ((s, v), ()) = tokio::join!(lab.post(&sid, "cancel", json!({})), async {
        lab.see(&sid, "stopping", |l| {
            l["termination"]["state"] == "in_progress"
        })
        .await;
        kill(executor);
    });
    assert_eq!((s, code(&v)), (502, "COMMAND_UNCERTAIN"), "{v}");
    let _ = lab.h.executor.take().unwrap().wait().await;
    lab.still_held(&sid).await;
    lab.h.spawn_executor().await;
    lab.see(&sid, "replaced", |l| {
        l["failure"]["code"] == "EXECUTOR_REPLACED"
    })
    .await;
    lab.still_held(&sid).await;
    let (_, v) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!("/sessions/{sid}/commands"),
            None,
        )
        .await;
    for c in v["commands"].as_array().unwrap() {
        assert!(c["send_count"].as_i64().unwrap() <= 1, "{c}");
        assert!(
            c["type"] != "session.stop" || c["state"] != "COMPLETED",
            "{c}"
        );
    }
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
}

/// Native executions do not run side by side: the second instruction is refused, whichever way it
/// comes, and leaves nothing behind. Of several at the same time one gets through.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn one_native_execution_at_a_time() {
    let lab = lab().await;
    let other = lab.h.register_workspace(&lab.cookie, "other-ws").await;
    let ids = [
        "req-one-0001",
        "req-one-0002",
        "req-one-0003",
        "req-one-0004",
    ];
    let wids = [&lab.wid, &other, &lab.wid, &other];
    let calls = ids
        .iter()
        .zip(wids)
        .map(|(id, w)| lab.try_create(w, HOLD, id));
    let answers = futures_util::future::join_all(calls).await;
    let started: Vec<_> = answers.iter().filter(|(s, _)| *s == 201).collect();
    assert_eq!(started.len(), 1, "{answers:?}");
    for (s, v) in answers.iter().filter(|(s, _)| *s != 201) {
        assert_eq!((*s, code(v)), (409, "RUNTIME_BUSY"), "{v}");
        let text = v.to_string();
        assert!(!text.contains("exec-") && !text.contains("pids"), "{text}");
    }
    assert_eq!(lab.h.spawn_count(), 1);
    let sid = started[0].1["id"].as_str().unwrap();
    lab.running(sid).await;
    let j = r2a_journal(&lab.h).await;
    let rows = j.list_agent_sessions("owner").await.unwrap().len();
    let (s, v) = lab.try_create(&other, ONE, "req-one-0005").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), rows);
    let (s, v) = lab.post(sid, "cancel", json!({})).await;
    assert_eq!(s, 200, "{v}");
    let (s, v) = lab.try_create(&other, ONE, "req-one-0005").await;
    assert_eq!(s, 201, "the same id may be used again: {v}");
}

/// Whoever is not logged in learns nothing about the Executor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_state_of_the_executor_is_not_public() {
    let lab = lab().await;
    lab.link("responsive").await;
    let (s, _, body) = raw(lab.h.port, "GET", "/executor/status", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 401, "{body}");
    assert!(!body.contains("exi-"));
}
