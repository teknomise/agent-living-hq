//! Independent review E04-B1-R1: registry-level reproducers. A FAILING test is a finding; each
//! asserts the SAFE expectation. Scratch only, never part of the implementation tree.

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

async fn finish(j: &Journal, aid: &str, phase: AttemptPhase) {
    j.attempt_update(aid, phase, "", 0, "out", false, "", "")
        .await
        .expect("attempt_update");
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

/// R1 — a late write from an OLD attempt's watcher must not change the session of the NEW attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_late_event_from_old_attempt_must_not_overwrite_new_attempt() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 1).await;
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
    j.update_agent_session(&sid, ExecutionState::Completed, "", "", 0, Observation::Executor).await.unwrap();
    assert_eq!(open(&j, &sid, 2, "req-new-0001").await, OpenOutcome::Opened);
    j.update_agent_session(&sid, ExecutionState::Starting, "", "", 0, Observation::Local).await.unwrap();
    // The watcher of attempt 1 (already past its is_terminal check) now reports attempt 1's result.
    let late = j
        .update_agent_session(&sid, ExecutionState::Completed, "", "", 9, Observation::Executor)
        .await;
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    let claim = j.active_claim(&sid).await.unwrap();
    eprintln!("R1 late write result={late:?} status={} claim={:?}", s.status, claim.map(|c| c.attempt_id));
    assert!(
        late.is_err() && s.status == "starting",
        "session of an ACTIVE new attempt was overwritten by a late event of the old attempt: status={}",
        s.status
    );
}

/// R2 — settled -> starting must only happen together with a new attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_settled_to_starting_without_a_new_attempt() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 2).await;
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
    j.update_agent_session(&sid, ExecutionState::Completed, "", "", 0, Observation::Executor).await.unwrap();
    let r = j
        .update_agent_session(&sid, ExecutionState::Starting, "", "", 0, Observation::Local)
        .await;
    let claim = j.active_claim(&sid).await.unwrap();
    eprintln!("R2 result={r:?} claim_present={}", claim.is_some());
    assert!(r.is_err(), "session says 'starting' but no attempt holds the active claim");
}

/// R3 — running must not regress to starting (same attempt).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_running_regresses_to_starting_and_executing() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 3).await;
    let aid = format!("{sid}-a1");
    finish(&j, &aid, AttemptPhase::Running).await;
    j.update_agent_session(&sid, ExecutionState::Running, "", "", 0, Observation::Executor).await.unwrap();
    let s = j.update_agent_session(&sid, ExecutionState::Starting, "", "", 0, Observation::Executor).await;
    let a = j.attempt_update(&aid, AttemptPhase::Executing, "", 0, "", false, "", "").await;
    eprintln!("R3 session running->starting={s:?} attempt running->executing={a:?}");
    assert!(s.is_err() && a.is_err(), "RUNNING regressed without a new attempt");
}

/// R4 — UNKNOWN -> COMPLETED/FAILED is accepted with no proof at all (empty exit/report/output).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_unknown_to_completed_needs_no_evidence() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 4).await;
    let aid = format!("{sid}-a1");
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "").await.unwrap();
    let r = j.attempt_update(&aid, AttemptPhase::Completed, "", 0, "", false, "", "").await;
    let claim = j.active_claim(&sid).await.unwrap();
    eprintln!("R4 unknown->completed with empty evidence={r:?} claim_released={}", claim.is_none());
    assert!(r.is_err(), "UNKNOWN settled as COMPLETED with no exit/report/evidence; claim released");
}

/// R5 — terminal attempt update and session update are two separate writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_crash_between_terminal_attempt_and_session_update() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 5).await;
    let aid = format!("{sid}-a1");
    j.update_agent_session(&sid, ExecutionState::Running, "", "", 0, Observation::Executor).await.unwrap();
    finish(&j, &aid, AttemptPhase::Running).await;
    // crash here: attempt terminal committed (claim released atomically) ...
    finish(&j, &aid, AttemptPhase::Completed).await;
    // ... session update never happens. Nothing in the registry repairs it:
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    let claim = j.active_claim(&sid).await.unwrap();
    eprintln!("R5 session.status={} claim_present={} open_attempts={}", s.status, claim.is_some(), j.list_open_attempts().await.unwrap().len());
    assert_eq!(s.status, "completed", "session still says '{}' although its only attempt ended", s.status);
}

/// R6 — racing terminal writers: exactly one terminal phase, claim released, ended_ms set once.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r1_concurrent_terminal_writers() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.unwrap();
    for round in 0..6 {
        let sid = register(&j, 60 + round).await;
        let aid = format!("{sid}-a1");
        finish(&j, &aid, AttemptPhase::Running).await;
        let mut tasks = Vec::new();
        for (i, ph) in [AttemptPhase::Completed, AttemptPhase::Failed, AttemptPhase::Cancelled, AttemptPhase::Completed, AttemptPhase::Failed, AttemptPhase::CancelUnverified].into_iter().enumerate() {
            let (j, aid) = (j.clone(), aid.clone());
            tasks.push(tokio::spawn(async move {
                (ph, j.attempt_update(&aid, ph, "", i as i64, "o", false, "", "").await)
            }));
        }
        let mut oks = Vec::new();
        for t in tasks {
            let (ph, r) = t.await.unwrap();
            if r.is_ok() { oks.push(ph); }
        }
        let a = j.get_attempt(&aid).await.unwrap().unwrap();
        assert!(oks.iter().all(|p| p.as_str() == a.phase || (*p == AttemptPhase::CancelUnverified && a.phase == "CANCELLED")),
            "round {round}: successful writers {oks:?} disagree with stored {}", a.phase);
        assert!(a.ended_ms > 0);
        assert!(j.active_claim(&sid).await.unwrap().is_none(), "claim leaked");
    }
}

/// R8 — referential integrity: an attempt/claim for a session that does not exist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_open_attempt_for_nonexistent_session() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let r = open(&j, "ses-ghost", 1, "req-ghost-0001").await;
    eprintln!("R8 open_attempt(ghost)={r:?} claim={:?}", j.active_claim("ses-ghost").await.unwrap().is_some());
    assert_ne!(r, OpenOutcome::Opened, "orphan attempt + claim created for a session that does not exist");
}

/// R9 — attempt numbers are caller supplied and not required to be sequential.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_attempt_number_gap_is_accepted() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 9).await;
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
    let r = open(&j, &sid, 7, "req-gap-00001").await;
    eprintln!("R9 attempt_no=7 after 1 -> {r:?}");
    assert_ne!(r, OpenOutcome::Opened, "attempt 7 opened right after attempt 1");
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
    assert_eq!(open_n, 1, "two attempts of one session are open (E03 data inconsistent); migration neither repaired nor flagged it");
}

/// R10c — legacy CANCEL_UNVERIFIED (ended) gets no claim -> follow-up allowed after migration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_migrate_legacy_cancel_unverified_gets_no_claim() {
    let (_db, j, raw) = legacy_db().await;
    raw_insert_legacy(&raw, "ses-l3", "cancel_unverified", &[(1, "CANCEL_UNVERIFIED", 500)]).await;
    j.migrate().await.unwrap();
    let r = open(&j, "ses-l3", 2, "req-after-cu-0001").await;
    eprintln!("R10c follow-up after legacy CANCEL_UNVERIFIED -> {r:?}");
    assert_eq!(r, OpenOutcome::ActiveAttempt, "unverified cancellation granted a new attempt");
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
        RegisterOutcome::Replayed(existing) => eprintln!("R11 replay returns sid={} ws={} (requested ws-OTHER)", existing.sid, existing.workspace_id),
        RegisterOutcome::Created => panic!("duplicate registration"),
    }
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 1);
    let _ = sid;
}

/// R12 — CANCEL_UNVERIFIED at registry level.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_cancel_unverified_releases_claim_and_resolves_without_evidence() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let sid = register(&j, 12).await;
    let aid = format!("{sid}-a1");
    finish(&j, &aid, AttemptPhase::Running).await;
    finish(&j, &aid, AttemptPhase::CancelUnverified).await;
    let claim = j.active_claim(&sid).await.unwrap();
    let r = open(&j, &sid, 2, "req-cu-follow-01").await;
    eprintln!("R12 after CANCEL_UNVERIFIED: claim_present={} follow-up={r:?}", claim.is_some());
    assert!(claim.is_some(), "claim released while process stop is unproven");
    assert_eq!(r, OpenOutcome::ActiveAttempt);
}
