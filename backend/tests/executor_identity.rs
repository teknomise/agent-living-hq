//! AHQ-E04-B1-R2B F2, Executor half: the real Executor binary over its real authenticated socket.
//! This test process plays the Control Plane (it writes its own identity pin). Workloads are
//! synthetic `poc-fixture` processes, not a coding runtime.

use agent_hq_backend::framing::{read_frame, write_frame};
use agent_hq_backend::identity::{current_starttime, current_uid};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};

struct Exec {
    dir: PathBuf,
    child: Child,
}

async fn boot(dir: &Path) -> Child {
    let ready = dir.join("ready");
    let _ = std::fs::remove_file(&ready);
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-hq-executor"))
        .env("POC01_SOCKET_DIR", dir.join("ipc"))
        .env("POC01_LEDGER_PATH", dir.join("ledger.jsonl"))
        .env("POC01_EXTERNAL_EPOCH_PATH", dir.join("epoch.txt"))
        .env("POC01_CP_IDENTITY_FILE", dir.join("cp.identity"))
        .env("POC01_FIXTURE_BIN", env!("CARGO_BIN_EXE_poc-fixture"))
        .env("POC01_READY_FILE", &ready)
        .env("POC01_SPAWN_COUNT_FILE", dir.join("count.txt"))
        .env("POC01_ALLOW_UNVERIFIED_CGROUP", "1")
        .env("POC07_SPOOL_DIR", dir.join("spool"))
        .env("POC03_WORKSPACE_ROOT", dir.join("ws"))
        .kill_on_drop(true)
        .spawn()
        .expect("executor");
    let t0 = Instant::now();
    while !ready.exists() {
        assert!(t0.elapsed() < Duration::from_secs(20), "start timeout");
        assert!(matches!(child.try_wait(), Ok(None)), "executor exited");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    child
}

impl Exec {
    async fn start() -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("r2b-exec-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("cp.identity"),
            format!(
                "principal=cp\nuid={}\npid={}\nstarttime={}\ncgroup=\n",
                current_uid(),
                std::process::id(),
                current_starttime()
            ),
        )
        .unwrap();
        let child = boot(&dir).await;
        Exec { dir, child }
    }

    async fn restart(&mut self) {
        let _ = self.child.kill().await;
        self.child = boot(&self.dir).await;
    }

    async fn ask(&self, mut v: Value) -> Value {
        v["protocol_version"] = json!(1);
        v["request_id"] = json!("r1");
        let mut s = UnixStream::connect(self.dir.join("ipc/executor.sock"))
            .await
            .expect("connect");
        write_frame(&mut s, &v).await.expect("write");
        read_frame(&mut s).await.expect("read").expect("answer")
    }

    async fn spawn(&self, key: &str, sid: &str) -> Value {
        self.ask(
            json!({"type": "SpawnRequest", "idempotency_key": key, "session_id": sid,
            "payload": {"fixture_mode": "hold"}}),
        )
        .await
    }

    async fn query(&self, sid: &str) -> Value {
        self.ask(json!({"type": "QueryState", "session_id": sid}))
            .await
    }
}

impl Drop for Exec {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// T01 + T03: a boot has one identity, shown on Ping / Spawn / QueryState / errors; a restart gets
/// a new one while the ledger epoch stays the same; what the predecessor spawned stays attributed
/// to the predecessor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t01_t03_instance_id_is_per_boot_and_independent_of_the_ledger_epoch() {
    let mut x = Exec::start().await;
    let ping = x.ask(json!({"type": "Ping"})).await;
    let first = ping["executor_instance_id"]
        .as_str()
        .expect("id")
        .to_string();
    assert!(first.starts_with("exi-") && first.len() == 36, "{first}");
    assert_eq!(
        x.ask(json!({"type": "Ping"})).await["executor_instance_id"],
        json!(first)
    );

    let spawned = x.spawn("key-1", "exec-1").await;
    assert_eq!(spawned["ok"], json!(true), "{spawned}");
    for v in [
        &spawned,
        &x.query("exec-1").await,
        &x.spawn("key-1", "exec-1").await, // idempotent replay
    ] {
        assert_eq!(v["executor_instance_id"], json!(first), "{v}");
        assert_eq!(v["spawn_instance_id"], json!(first), "{v}");
    }
    let missing = x.query("exec-none").await;
    assert_eq!(missing["error_code"], json!("NOT_FOUND"));
    assert_eq!(missing["executor_instance_id"], json!(first));

    x.restart().await;
    let ping2 = x.ask(json!({"type": "Ping"})).await;
    let second = ping2["executor_instance_id"]
        .as_str()
        .expect("id")
        .to_string();
    assert_ne!(second, first, "a new boot is a new instance");
    assert_eq!(
        ping2["ledger_epoch"], ping["ledger_epoch"],
        "same ledger, same epoch"
    );

    let old = x.query("exec-1").await;
    assert_eq!(old["executor_instance_id"], json!(second), "{old}");
    assert_eq!(old["spawn_instance_id"], json!(first), "{old}");
    let replay = x.spawn("key-1", "exec-1").await;
    assert_eq!(replay["replayed"], json!(true), "{replay}");
    assert_eq!(
        replay["spawn_instance_id"],
        json!(first),
        "never re-attributed"
    );
    let new = x.spawn("key-2", "exec-2").await;
    assert_eq!(new["spawn_instance_id"], json!(second), "{new}");
    assert_eq!(new["ledger_epoch"], ping["ledger_epoch"]);

    for v in [&spawned, &new] {
        if let Some(pid) = v["pid"].as_i64() {
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

fn count(x: &Exec) -> String {
    std::fs::read_to_string(x.dir.join("count.txt")).unwrap_or_default()
}

/// E04.06 T06/T07/T16, Executor half: an id that was closed because it had not arrived is refused
/// when it arrives after all, also by the next Executor. Closing never touches an id in use.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0406_a_closed_command_id_never_runs() {
    let mut x = Exec::start().await;
    let close = |id: &str| json!({"type": "QueryState", "payload": {"idempotency_key": id, "void_if_absent": true}});
    let closed = x.ask(close("late-1")).await;
    assert_eq!(closed["never_spawned"], json!(true), "{closed}");
    for boot in 0..2 {
        let v = x.spawn("late-1", "exec-late").await;
        assert_eq!(v["error_code"], json!("COMMAND_VOID"), "{boot} {v}");
        assert_eq!(x.query("exec-late").await["error_code"], json!("NOT_FOUND"));
        x.restart().await;
    }
    assert_eq!(x.ask(close("late-2")).await["never_spawned"], json!(true));
    let stop =
        json!({"type": "CancelRequest", "idempotency_key": "late-2", "session_id": "exec-used"});
    let before = count(&x);
    let used = x.spawn("used-1", "exec-used").await;
    assert_ne!(count(&x), before);
    let v = x.ask(stop).await;
    assert_eq!(
        (&v["error_code"], &v["effect"]),
        (&json!("COMMAND_VOID"), &json!("refused")),
        "{v}"
    );
    assert_ne!(x.query("exec-used").await["phase"], json!("CANCELLED"));
    let still = x.ask(close("used-1")).await;
    assert_ne!(still["never_spawned"], json!(true), "{still}");
    assert_eq!(still["session_id"], json!("exec-used"), "{still}");
    unsafe { libc::kill(-(used["pid"].as_i64().unwrap() as i32), libc::SIGKILL) };
}

/// E04.06 T15, Executor half: a command bound to another ledger is refused, and leaves no record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0406_a_command_bound_to_another_ledger_is_refused() {
    let mut x = Exec::start().await;
    let ledger = x.ask(json!({"type": "Ping"})).await["ledger"].clone();
    let spawn = |id: &str, r: &Value| {
        json!({"type": "SpawnRequest", "idempotency_key": id, "session_id": format!("exec-{id}"),
               "ledger_ref": r, "payload": {"fixture_mode": "echo"}})
    };
    assert_eq!(x.ask(spawn("b-1", &ledger["ref"])).await["ok"], json!(true));
    x.restart().await;
    let same = x.ask(json!({"type": "Ping"})).await["ledger"].clone();
    assert_eq!(same["ref"], ledger["ref"], "a restart keeps the ledger");
    assert!(same["entries"].as_i64() > ledger["entries"].as_i64());
    let _ = x.child.kill().await;
    std::fs::remove_file(x.dir.join("ledger.jsonl")).unwrap();
    x.child = boot(&x.dir).await;
    let before = count(&x);
    let v = x.ask(spawn("b-1", &ledger["ref"])).await;
    assert_eq!(v["error_code"], json!("LEDGER_CHANGED"), "{v}");
    assert_eq!(count(&x), before, "nothing ran a second time");
    let q = json!({"type": "QueryState", "payload": {"idempotency_key": "b-1"}});
    assert_eq!(x.ask(q).await["error_code"], json!("NOT_FOUND"));
}

/// E04.05, Executor half: a reservation made under another policy starts nothing and claims nothing.
/// The Executor looks for itself, whatever the Control Plane decided.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0405_a_reservation_under_another_policy_starts_nothing() {
    let x = Exec::start().await;
    let ping = json!({"type": "Ping", "payload": {"admission": true}});
    let now = x.ask(ping).await["resources"]["policy"]["revision"].clone();
    assert!(now.as_str().unwrap().starts_with("rp-"), "{now}");
    let before = count(&x);
    std::fs::create_dir_all(x.dir.join("ws/w")).unwrap();
    let v = x
        .ask(
            json!({"type": "SpawnRequest", "idempotency_key": "p-1", "session_id": "exec-p1",
            "payload": {"fixture_mode": "opencode", "prompt": "x", "workdir": "w",
                        "resources": {"policy_revision": "rp-of-before"}}}),
        )
        .await;
    assert_eq!(v["error_code"], json!("POLICY_CHANGED"), "{v}");
    assert_eq!(count(&x), before);
    let q = json!({"type": "QueryState", "payload": {"idempotency_key": "p-1"}});
    assert_eq!(x.ask(q).await["error_code"], json!("NOT_FOUND"));
}

/// E04.06 T09/T12, Executor half: input and stop run once per id; a repetition gets the recorded
/// outcome, also from the next Executor; without an id they are refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0406_input_and_stop_run_once_per_id() {
    let mut x = Exec::start().await;
    let spawned = x.spawn("io-1", "exec-io").await;
    assert_eq!(spawned["ok"], json!(true), "{spawned}");
    let stop = |id: &str| json!({"type": "CancelRequest", "idempotency_key": id, "session_id": "exec-io", "payload": {"grace_ms": 500}});
    let mut unnamed = stop("");
    unnamed.as_object_mut().unwrap().remove("idempotency_key");
    let v = x.ask(unnamed).await;
    assert_eq!(v["error_code"], json!("INVALID_REQUEST"), "{v}");
    let (a, b) = tokio::join!(x.ask(stop("stop-1")), x.ask(stop("stop-1")));
    let (ran, replayed): (Vec<_>, Vec<_>) = [a, b].into_iter().partition(|v| v["replayed"] != true);
    assert_eq!((ran.len(), replayed.len()), (1, 1), "{ran:?} {replayed:?}");
    assert_eq!(ran[0]["effect"], json!("applied"), "{ran:?}");
    x.restart().await;
    let again = x.ask(stop("stop-1")).await;
    assert_eq!(again["replayed"], json!(true), "{again}");
    assert_eq!(again["outcome"], json!("applied:CANCELLED"), "{again}");
    let other = json!({"type": "InputRequest", "idempotency_key": "stop-1", "session_id": "exec-io", "payload": {"data": "x"}});
    assert_eq!(
        x.ask(other).await["error_code"],
        json!("IDEMPOTENCY_CONFLICT")
    );
}
