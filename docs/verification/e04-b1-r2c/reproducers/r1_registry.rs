#![allow(dead_code, unused_imports, unreachable_patterns)]
// Independent review E04-B1-R1: registry-level reproducers. A FAILING test is a finding; each
// asserts the SAFE expectation. Scratch only, never part of the implementation tree.

use agent_hq_backend::journal::Journal;
use agent_hq_backend::session_state::{AttemptPhase, ExecutionState, RegistryError};
use agent_hq_backend::session_store::{
    NewAttempt, NewSession, Observation, OpenOutcome, RegisterOutcome,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::Surreal;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

static COUNTER: AtomicU64 = AtomicU64::new(1);
const PASS: &str = "e04-synthetic-pass";

fn surreal_bin() -> String {
    std::env::var("AHQ_SURREAL_BIN")
        .or_else(|_| std::env::var("POC07_SURREAL_BIN"))
        .unwrap_or_else(|_| "/workspace/poc07run/bin/surreal".to_string())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral")
        .local_addr()
        .expect("local addr")
        .port()
}

struct Db {
    dir: PathBuf,
    port: u16,
    child: Option<Child>,
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Db {
    async fn start() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("e04-registry-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut db = Db {
            dir,
            port: free_port(),
            child: None,
        };
        db.spawn().await;
        db
    }

    async fn spawn(&mut self) {
        let slog = std::fs::File::create(self.dir.join(format!("surreal-{}.log", self.port)))
            .expect("log");
        let serr = slog.try_clone().expect("clone");
        let mut child = Command::new(surreal_bin())
            .args([
                "start",
                "--user",
                "root",
                "--pass",
                PASS,
                "--bind",
                &format!("127.0.0.1:{}", self.port),
                &format!("surrealkv://{}", self.dir.join("data").display()),
            ])
            .stdout(std::process::Stdio::from(slog))
            .stderr(std::process::Stdio::from(serr))
            .spawn()
            .unwrap_or_else(|e| panic!("spawn surreal {}: {e}", surreal_bin()));
        let t0 = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", self.port)).await.is_ok() {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(30),
                "surreal start timeout"
            );
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("surreal exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.child = Some(child);
    }

    /// SIGKILL the database (no clean shutdown) and start it again on the same data directory.
    async fn kill_and_restart(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
        self.spawn().await;
    }

    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    async fn journal(&self) -> Journal {
        Journal::connect(&self.url(), "e04ns", "e04", "root", PASS)
            .await
            .expect("journal connect")
    }

    async fn raw(&self) -> Surreal<Any> {
        let c = Surreal::<Any>::init();
        c.connect(self.url()).await.expect("raw connect");
        c.signin(Root {
            username: "root".to_string(),
            password: PASS.to_string(),
        })
        .await
        .expect("raw signin");
        c.use_ns("e04ns").use_db("e04").await.expect("raw use");
        c
    }
}

fn new_session<'a>(sid: &'a str, crid: &'a str, aid: &'a str, cmd: &'a str) -> NewSession<'a> {
    NewSession {
        sid,
        owner: "owner",
        client_request_id: crid,
        workspace_id: "ws-1",
        workspace_name: "proj",
        title: "t",
        prompt: "do it",
        attempt_id: aid,
        command_id: cmd,
        work_context_json: r#"{"agent_profile":{"principal":"owner","revision":3}}"#,
        scope: None,
        acceptance: None,
        profile_principal: "owner",
        profile_revision: 3,
    }
}

async fn register(j: &Journal, n: u32) -> String {
    let sid = format!("ses-reg{n:04}");
    let aid = format!("{sid}-a1");
    let cmd = format!("hq-{sid}-a1");
    let crid = format!("req-reg-{n:04}");
    match j
        .register_session(&new_session(&sid, &crid, &aid, &cmd))
        .await
        .expect("register")
    {
        RegisterOutcome::Created => {}
        other => panic!("expected Created: {other:?}"),
    }
    sid
}

async fn open(j: &Journal, sid: &str, no: i64, crid: &str) -> OpenOutcome {
    let aid = format!("{sid}-a{no}");
    let cmd = format!("hq-{sid}-a{no}");
    j.open_attempt(&NewAttempt {
        attempt_id: &aid,
        sid,
        attempt_no: no,
        command_id: &cmd,
        client_request_id: crid,
        prompt: "follow up",
        native_session_id: "ses_native_1",
    })
    .await
    .expect("open_attempt")
}

// ============================== reviewer tests ==============================

async fn raw_insert_legacy(raw: &Surreal<Any>, sid: &str, status: &str, attempts: &[(i64, &str, i64)]) {
    raw.query(
        "CREATE agent_session SET sid=$sid, owner_principal='owner', client_request_id=$crid, \
         workspace_id='ws-1', workspace_name='proj', runtime='opencode', native_session_id='ses_n', \
         model='', status=$st, title='t', created_ms=10, last_activity_ms=20, event_cursor=0, \
         work_context_json='';",
    )
    .bind(("sid", sid.to_string()))
    .bind(("crid", format!("req-{sid}")))
    .bind(("st", status.to_string()))
    .await
    .expect("send")
    .check()
    .expect("legacy session");
    for (no, phase, ended) in attempts {
        raw.query(
            "CREATE execution_attempt SET attempt_id=$aid, sid=$sid, attempt_no=$no, \
             executor_session_id='exec-1', command_id=$cmd, client_request_id=$crid, prompt='p', \
             phase=$ph, native_session_id='ses_n', started_ms=10, ended_ms=$ended, last_seq=0, \
             output='', output_truncated=false, exit_json='', report_json='', spawn_count=1;",
        )
        .bind(("aid", format!("{sid}-a{no}")))
        .bind(("sid", sid.to_string()))
        .bind(("no", *no))
        .bind(("cmd", format!("hq-{sid}-a{no}")))
        .bind(("crid", format!("req-{sid}-{no}")))
        .bind(("ph", phase.to_string()))
        .bind(("ended", *ended))
        .await
        .expect("send")
        .check()
        .expect("legacy attempt");
    }
}

async fn legacy_db() -> (Db, Journal, Surreal<Any>) {
    let db = Db::start().await;
    let j = db.journal().await;
    j.ensure_schema().await.expect("v1");
    j.migrate_v2().await.expect("v2");
    j.migrate_v3().await.expect("v3");
    let raw = db.raw().await;
    (db, j, raw)
}

/// R10a — legacy row: terminal phase but ended_ms=0 -> migration invents a claim (blocks forever).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_legacy_terminal_phase_with_zero_ended() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l1", "completed", &[(1, "COMPLETED", 0)]).await;
    j.migrate().await.unwrap();
    let claim = j.active_claim("ses-l1").await.unwrap();
    eprintln!("R10a claim for COMPLETED/ended_ms=0 attempt: {}", claim.is_some());
    assert!(claim.is_none(), "migration created a claim for an attempt whose phase is COMPLETED");
}

/// R10b — legacy row: two open attempts on one session -> one has no claim.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_legacy_two_open_attempts() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l2", "running", &[(1, "RUNNING", 0), (2, "REQUESTED", 0)]).await;
    j.migrate().await.unwrap();
    let open_n = j.list_open_attempts().await.unwrap().len();
    let claim = j.active_claim("ses-l2").await.unwrap().map(|c| c.attempt_id);
    eprintln!("R10b open attempts={open_n} claim_holder={claim:?}");
    assert_eq!(open_n, 2); assert!(!j.list_diagnostics("ses-l2").await.unwrap().is_empty(), "not flagged"); assert_ne!(open(&j, "ses-l2", 3, "req-l2-0003").await, OpenOutcome::Opened);
}

/// R10c — legacy CANCEL_UNVERIFIED (ended) gets no claim -> follow-up allowed after migration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_legacy_cancel_unverified_gets_no_claim() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l3", "cancel_unverified", &[(1, "CANCEL_UNVERIFIED", 500)]).await;
    j.migrate().await.unwrap();
    let r = open(&j, "ses-l3", 2, "req-after-cu-0001").await;
    eprintln!("R10c follow-up after legacy CANCEL_UNVERIFIED -> {r:?}");
    assert_ne!(r, OpenOutcome::Opened, "unverified cancellation granted a new attempt");
}

/// R10d — legacy status outside the typed set: what does migration do?
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_legacy_unexpected_status_value() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l4", "weird", &[(1, "COMPLETED", 5)]).await;
    let r = j.migrate().await;
    eprintln!("R10d migrate with status='weird' -> {r:?}");
    assert!(r.is_ok(), "startup migration aborts on one unexpected legacy value: {r:?}");
}

/// R10e — interrupted migration: partial state, rerun converges without duplicates.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_interrupted_midway_converges() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l5", "running", &[(1, "RUNNING", 0)]).await;
    raw_insert_legacy(&raw, "ses-l6", "running", &[(1, "RUNNING", 0)]).await;
    j.migrate().await.unwrap();
    // simulate an interruption after the registry backfill but before claims/version were done
    raw.query("DELETE session_active_attempt WHERE sid='ses-l6'; UPDATE agent_session SET registry_rev=NONE, profile_principal=NONE WHERE sid='ses-l6'; DELETE schema_version WHERE version=4;")
        .await.unwrap().check().unwrap();
    j.migrate().await.unwrap();
    j.migrate().await.unwrap();
    for sid in ["ses-l5", "ses-l6"] {
        assert!(j.active_claim(sid).await.unwrap().is_some(), "{sid} claim");
        let s = j.get_agent_session(sid).await.unwrap().unwrap();
        assert_eq!(s.registry_rev, 1);
    }
    let mut r = raw.query("SELECT version FROM schema_version WHERE version = 4;").await.unwrap();
    let rows: Vec<serde_json::Value> = r.take(0).unwrap();
    assert_eq!(rows.len(), 1);
    let mut r = raw.query("SELECT sid FROM session_active_attempt;").await.unwrap();
    let rows: Vec<serde_json::Value> = r.take(0).unwrap();
    assert_eq!(rows.len(), 2, "no duplicate claims");
}

/// R11 — same request id with a DIFFERENT payload (workspace + prompt) at registry level.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_register_same_request_id_different_payload() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 11).await; // req-reg-0011, workspace ws-1, prompt "do it"
    let mut other = new_session("ses-diff", "req-reg-0011", "ses-diff-a1", "hq-ses-diff-a1");
    other.workspace_id = "ws-OTHER";
    other.prompt = "a completely different prompt";
    let r = j.register_session(&other).await.unwrap();
    match r {
        RegisterOutcome::Replayed(existing) => panic!("other payload got sid={} ws={}", existing.sid, existing.workspace_id),
        RegisterOutcome::Created => panic!("duplicate registration"),
        _ => {}
    }
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 1);
    let _ = sid;
}

