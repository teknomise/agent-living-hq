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
        let dir = std::env::temp_dir().join(format!("r2b-exec-{}", std::process::id()));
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
