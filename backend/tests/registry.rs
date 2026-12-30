//! AHQ-E04.01 persistent session registry tests (real SurrealDB, no Executor, no runtime).
//!
//! These prove the registry itself: migration of E03-shaped data, persistence across a
//! connection loss and a SIGKILL of the database, the typed state machine as enforced by the
//! database write path, and the one-active-attempt guarantee under real concurrency. HTTP-level
//! behaviour (concurrent follow-ups, a single spawn, UNKNOWN blocking) is in `tests/sessions.rs`.

use agent_hq_backend::journal::Journal;
use agent_hq_backend::queue_store::{Admitted, Enqueue, WriterOut};
use agent_hq_backend::resources::{Amounts, Reason};
use agent_hq_backend::session_state::{
    AttemptPhase, EvidenceSource, ExecutionState, RegistryError, TerminalEvidence,
};
use agent_hq_backend::session_store::{
    Holder, NewAttempt, NewSession, Observation, OpenOutcome, RegisterOutcome, Reservation,
};
use agent_hq_backend::workspace::Place;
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
        // The port opens before the database serves (503 meanwhile, seconds on a loaded machine).
        let t0 = Instant::now();
        loop {
            match Journal::connect(&self.url(), "e04ns", "e04", "root", PASS).await {
                Ok(j) => return j,
                Err(e) if e.contains("503") && t0.elapsed() < Duration::from_secs(60) => {}
                Err(e) => panic!("journal connect: {e}"),
            }
        }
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

/// Evidence that really proves `phase` for this attempt (command id + Executor session match).
fn proof(a: &agent_hq_backend::session_store::AttemptOut, phase: AttemptPhase) -> TerminalEvidence {
    let clean = serde_json::json!({"status":"VerifiedCleanWithinSession","direct_child_reaped":true,
        "session_empty":true,"io_end_observed":true,"io_workers_joined":true,"subtree_verified":true,"unattributed":[],"escaped":[],"zombies":[]});
    TerminalEvidence {
        source: if phase == AttemptPhase::Cancelled {
            EvidenceSource::ExecutorCancel
        } else {
            EvidenceSource::ExecutorExit
        },
        command_id: a.command_id.clone(),
        executor_session_id: a.executor_session_id.clone(),
        executor_instance_id: a.executor_instance_id.clone(),
        reason: format!("test_{phase}"),
        exit: Some(serde_json::json!({"success": phase != AttemptPhase::Failed, "code": 0})),
        report: Some(clean),
    }
}

/// Move an attempt to `phase`; an ended phase gets matching terminal evidence (after the attempt
/// has been dispatched to a fake Executor session, as in the real flow).
async fn finish(j: &Journal, aid: &str, phase: AttemptPhase) {
    let ev = if phase.is_ended() {
        let mut a = j.get_attempt(aid).await.unwrap().expect("attempt");
        if a.executor_session_id.is_empty() {
            j.attempt_mark_dispatched(aid, "exec-test-1", 1, 1, "")
                .await
                .expect("dispatch");
            a = j.get_attempt(aid).await.unwrap().expect("attempt");
        }
        Some(proof(&a, phase))
    } else {
        None
    };
    j.attempt_update(aid, phase, "", 0, "out", false, "", "", ev.as_ref())
        .await
        .expect("attempt_update");
}

// ---------------------------------------------------------------------------------------------

/// Rows written exactly as E03 wrote them (no v4 field) must migrate in place, keep their
/// content, and obtain the right identity / claim state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_rows_migrate_in_place() {
    let db = Db::start().await;
    let j = db.journal().await;
    // Schema exactly as it was at the E03 baseline (versions 1-3), no v4.
    j.ensure_schema().await.expect("v1");
    j.migrate_v2().await.expect("v2");
    j.migrate_v3().await.expect("v3");

    let raw = db.raw().await;
    let ctx = r#"{"agent_profile":{"principal":"owner","revision":2},"objective":"old"}"#;
    // (a) completed, (b) running with an open attempt, (c) UNKNOWN open attempt, (d) no profile
    // in its work context (older row).
    for (sid, status, phase, ended, ctxjson) in [
        ("ses-e03a", "completed", "COMPLETED", 1000_i64, ctx),
        ("ses-e03b", "running", "RUNNING", 0, ctx),
        ("ses-e03c", "unknown", "UNKNOWN", 0, ctx),
        ("ses-e03d", "failed", "FAILED", 2000, ""),
    ] {
        raw.query(
            "CREATE agent_session SET sid=$sid, owner_principal='owner', \
             client_request_id=$crid, workspace_id='ws-1', workspace_name='proj', \
             runtime='opencode', native_session_id='ses_native_x', model='m', status=$st, \
             title='t', created_ms=10, last_activity_ms=20, event_cursor=5, \
             work_context_json=$ctx;",
        )
        .bind(("sid", sid.to_string()))
        .bind(("crid", format!("req-{sid}")))
        .bind(("st", status.to_string()))
        .bind(("ctx", ctxjson.to_string()))
        .await
        .expect("session")
        .check()
        .expect("session ok");
        raw.query(
            "CREATE execution_attempt SET attempt_id=$aid, sid=$sid, attempt_no=1, \
             executor_session_id='exec-1', command_id=$cmd, client_request_id=$crid, \
             prompt='old prompt', phase=$ph, native_session_id='ses_native_x', started_ms=10, \
             ended_ms=$ended, last_seq=7, output='old output', output_truncated=false, \
             exit_json='', report_json='', spawn_count=1;",
        )
        .bind(("aid", format!("{sid}-a1")))
        .bind(("sid", sid.to_string()))
        .bind(("cmd", format!("hq-{sid}-a1")))
        .bind(("crid", format!("req-{sid}")))
        .bind(("ph", phase.to_string()))
        .bind(("ended", ended))
        .await
        .expect("attempt")
        .check()
        .expect("attempt ok");
    }

    // Apply the v4 migration (twice: it must be idempotent).
    j.migrate().await.expect("migrate (v4)");
    j.migrate().await.expect("migrate again");

    // Content untouched; registry fields have honest defaults.
    let a = j.get_agent_session("ses-e03a").await.unwrap().expect("a");
    assert_eq!(a.status, "completed");
    assert_eq!(a.native_session_id, "ses_native_x");
    assert_eq!(a.event_cursor, 5);
    assert_eq!(a.last_activity_ms, 20);
    assert_eq!(a.registry_rev, 1);
    assert_eq!(
        a.connection_state, "none",
        "settled session has no live runtime"
    );
    assert_eq!(a.last_observed_ms, 0, "never observed by the registry");
    assert_eq!(a.profile_principal, "owner");
    assert_eq!(a.profile_revision, 2);
    let b = j.get_agent_session("ses-e03b").await.unwrap().expect("b");
    assert_eq!(
        b.connection_state, "unknown",
        "live E03 session: not yet observed"
    );
    let d = j.get_agent_session("ses-e03d").await.unwrap().expect("d");
    assert_eq!(
        d.profile_principal, "",
        "no profile recorded is not invented"
    );
    let att = j.list_attempts("ses-e03a").await.unwrap();
    assert_eq!(att[0].prompt, "old prompt");
    assert_eq!(att[0].output, "old output");
    assert_eq!(
        att[0].executor_epoch, 0,
        "epoch of an E03 attempt is unknown, not guessed"
    );

    // Claims exist exactly for attempts that had not ended; none were duplicated.
    assert!(j.active_claim("ses-e03a").await.unwrap().is_none());
    assert!(j.active_claim("ses-e03d").await.unwrap().is_none());
    let cb = j.active_claim("ses-e03b").await.unwrap().expect("claim b");
    assert_eq!(cb.attempt_id, "ses-e03b-a1");
    assert!(j.active_claim("ses-e03c").await.unwrap().is_some());
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 2);

    // The migrated registry enforces the rules on E03 data.
    assert_eq!(
        open(&j, "ses-e03b", 2, "req-follow-b").await,
        OpenOutcome::ActiveAttempt
    );
    assert_eq!(
        open(&j, "ses-e03c", 2, "req-follow-c").await,
        // UNKNOWN is unresolved: refused, and reported as such (R2A F1).
        OpenOutcome::Unresolved
    );
    assert_eq!(
        open(&j, "ses-e03a", 2, "req-follow-a").await,
        OpenOutcome::Opened
    );
    assert_eq!(
        open(&j, "ses-e03d", 2, "req-follow-d").await,
        OpenOutcome::Opened
    );
    // The completed session can start again; the completed attempt stays terminal. R2B: opening
    // the attempt already moved the session, this write only confirms it.
    assert_eq!(
        j.get_agent_session("ses-e03a")
            .await
            .unwrap()
            .unwrap()
            .status,
        "starting"
    );
    j.update_agent_session(
        "ses-e03a",
        "ses-e03a-a2",
        None,
        ExecutionState::Starting,
        "",
        "",
        0,
        Observation::Local,
    )
    .await
    .expect("completed -> starting");

    // The database itself refuses a state outside the machine (defence in depth).
    let bad = raw
        .query("UPDATE agent_session SET status='finished' WHERE sid='ses-e03b';")
        .await
        .expect("send")
        .check();
    assert!(bad.is_err(), "DB must reject status outside the typed set");
    let bad = raw
        .query("UPDATE execution_attempt SET phase='DONE' WHERE attempt_id='ses-e03b-a1';")
        .await
        .expect("send")
        .check();
    assert!(bad.is_err(), "DB must reject phase outside the typed set");

    // Schema version 4 recorded exactly once.
    let mut r = raw
        .query("SELECT version FROM schema_version WHERE version = 4;")
        .await
        .unwrap();
    let rows: Vec<serde_json::Value> = r.take(0).unwrap();
    assert_eq!(rows.len(), 1);
}

/// Registry content survives a connection loss, and a SIGKILL of the database process.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registry_persists_across_reconnect_and_database_kill() {
    let mut db = Db::start().await;
    let sid = {
        let j = db.journal().await;
        j.migrate().await.expect("migrate");
        let sid = register(&j, 1).await;
        j.attempt_mark_dispatched(&format!("{sid}-a1"), "exec-9", 4, 7, "")
            .await
            .expect("dispatched");
        j.update_agent_session(
            &sid,
            &format!("{sid}-a1"),
            None,
            ExecutionState::Starting,
            "ses_native_9",
            "m/x",
            3,
            Observation::Executor,
        )
        .await
        .expect("starting");
        sid
    }; // journal (connection) dropped here

    let snapshot = |s: &agent_hq_backend::session_store::AgentSessionOut| {
        (
            s.sid.clone(),
            s.status.clone(),
            s.connection_state.clone(),
            s.native_session_id.clone(),
            s.profile_principal.clone(),
            s.registry_rev,
            s.workspace_id.clone(),
        )
    };
    let before = {
        let j = db.journal().await; // reconnect
        let s = j.get_agent_session(&sid).await.unwrap().expect("session");
        assert_eq!(s.status, "starting");
        assert_eq!(s.connection_state, "connected");
        assert_eq!(s.native_session_id, "ses_native_9");
        assert_eq!(
            s.registry_rev, 3,
            "created=1, dispatch acknowledgement (moves the session too, R2B), then one summary write"
        );
        let a = j.list_attempts(&sid).await.unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].executor_session_id, "exec-9");
        assert_eq!(a[0].executor_epoch, 7);
        assert_eq!(a[0].phase, "EXECUTING");
        assert!(j.active_claim(&sid).await.unwrap().is_some());
        snapshot(&s)
    };

    db.kill_and_restart().await; // SIGKILL, same data directory
    let j = db.journal().await;
    j.migrate().await.expect("migrate after restart is a no-op");
    let s = j
        .get_agent_session(&sid)
        .await
        .unwrap()
        .expect("session after kill");
    assert_eq!(snapshot(&s), before, "identical registry row after SIGKILL");
    assert_eq!(
        j.list_agent_sessions("owner").await.unwrap().len(),
        1,
        "no duplicate session"
    );
    assert_eq!(
        j.list_attempts(&sid).await.unwrap().len(),
        1,
        "no duplicate attempt"
    );
    assert!(
        j.active_claim(&sid).await.unwrap().is_some(),
        "claim persisted"
    );
    // Re-registering the same request returns the same identity, not a new one.
    let again = j
        .register_session(&new_session(
            "ses-other-sid",
            "req-reg-0001",
            "ses-other-sid-a1",
            "hq-x",
        ))
        .await
        .expect("replay");
    match again {
        RegisterOutcome::Replayed(existing) => assert_eq!(existing.sid, sid),
        other => panic!("expected Replayed: {other:?}"),
    }
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 1);
}

/// 8 racing registrations of the same (owner, client_request_id): one session, one attempt,
/// one claim; every other request gets the winner back.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_registration_of_one_request_yields_one_identity() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    let mut tasks = Vec::new();
    for i in 0..8 {
        let j = j.clone();
        tasks.push(tokio::spawn(async move {
            let sid = format!("ses-race{i}");
            let aid = format!("{sid}-a1");
            let cmd = format!("hq-{sid}-a1");
            j.register_session(&new_session(&sid, "req-same-0001", &aid, &cmd))
                .await
        }));
    }
    let mut created = 0;
    let mut replayed_sids = Vec::new();
    for t in tasks {
        match t.await.expect("join").expect("register") {
            RegisterOutcome::Created => created += 1,
            RegisterOutcome::Replayed(s) => replayed_sids.push(s.sid),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(created, 1, "exactly one registration wins");
    let sessions = j.list_agent_sessions("owner").await.unwrap();
    assert_eq!(sessions.len(), 1, "no duplicate session");
    assert!(replayed_sids.iter().all(|s| *s == sessions[0].sid));
    assert_eq!(j.list_attempts(&sessions[0].sid).await.unwrap().len(), 1);
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 1);
}

/// N racing follow-ups on one settled session: exactly one opens an attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_followups_open_exactly_one_attempt() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    let sid = register(&j, 2).await;
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Completed,
        "ses_native_1",
        "",
        0,
        Observation::Executor,
    )
    .await
    .expect("completed");
    assert!(
        j.active_claim(&sid).await.unwrap().is_none(),
        "claim released at completion"
    );

    // Same attempt number (what the API computes) and different numbers (a buggy caller):
    // exactly one consistent request wins.
    let mut tasks = Vec::new();
    for i in 0..8_i64 {
        let j = j.clone();
        let sid = sid.clone();
        tasks.push(tokio::spawn(async move {
            let no = if i % 2 == 0 { 2 } else { 2 + i };
            open(&j, &sid, no, &format!("req-follow-{i:04}")).await
        }));
    }
    let mut opened = 0;
    let mut refused = 0;
    for t in tasks {
        match t.await.expect("join") {
            OpenOutcome::Opened => opened += 1,
            OpenOutcome::ActiveAttempt | OpenOutcome::Unresolved => refused += 1,
            // R2B F10: an inconsistent number is refused even when it wins the race.
            OpenOutcome::NumberMismatch { expected } => {
                assert_eq!(expected, 2);
                refused += 1;
            }
            OpenOutcome::DuplicateRequest => panic!("distinct request ids"),
        }
    }
    assert_eq!(opened, 1, "exactly one follow-up opens an attempt");
    assert_eq!(refused, 7);
    let attempts = j.list_attempts(&sid).await.unwrap();
    assert_eq!(attempts.len(), 2, "first attempt + exactly one new attempt");
    let open_now: Vec<_> = attempts.iter().filter(|a| a.ended_ms == 0).collect();
    assert_eq!(open_now.len(), 1);
    let claim = j.active_claim(&sid).await.unwrap().expect("claim");
    assert_eq!(claim.attempt_id, open_now[0].attempt_id);
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 1);

    // The same request id replayed is recognised, not opened twice.
    let winner_crid = open_now[0].client_request_id.clone();
    assert_eq!(
        open(&j, &sid, 9, &winner_crid).await,
        OpenOutcome::DuplicateRequest
    );
}

/// UNKNOWN is not an ended phase: it keeps the claim, so no new attempt can open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_keeps_the_claim_until_a_proven_end() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 3).await;
    let aid = format!("{sid}-a1");
    // Ambiguous dispatch: the attempt is UNKNOWN.
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
        .await
        .expect("unknown");
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Unknown,
        "",
        "",
        0,
        Observation::Local,
    )
    .await
    .expect("session unknown");
    for i in 0..5 {
        assert_eq!(
            open(&j, &sid, 2, &format!("req-unk-{i:04}")).await,
            OpenOutcome::Unresolved,
            "UNKNOWN must not open a new attempt"
        );
    }
    assert_eq!(j.list_attempts(&sid).await.unwrap().len(), 1);
    assert!(j.list_attempts(&sid).await.unwrap()[0].ended_ms == 0);
    // Observation phases move among themselves and still hold the claim.
    finish(&j, &aid, AttemptPhase::Running).await;
    finish(&j, &aid, AttemptPhase::Unknown).await;
    assert!(j.active_claim(&sid).await.unwrap().is_some());
    // Only a proven end releases it, and only once.
    finish(&j, &aid, AttemptPhase::Completed).await;
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    finish(&j, &aid, AttemptPhase::Completed).await; // idempotent
    let a = &j.list_attempts(&sid).await.unwrap()[0];
    let first_end = a.ended_ms;
    assert!(first_end > 0);
    finish(&j, &aid, AttemptPhase::Completed).await;
    assert_eq!(
        j.list_attempts(&sid).await.unwrap()[0].ended_ms,
        first_end,
        "ended_ms set once"
    );
    assert_eq!(
        open(&j, &sid, 2, "req-after-unk").await,
        OpenOutcome::Opened
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invalid_transitions_are_rejected_and_leave_rows_unchanged() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 4).await;
    let aid = format!("{sid}-a1");

    // Attempt: ended phases are sinks; requested is initial only.
    finish(&j, &aid, AttemptPhase::Running).await;
    let err = j
        .attempt_update(
            &aid,
            AttemptPhase::Requested,
            "",
            0,
            "",
            false,
            "",
            "",
            None,
        )
        .await
        .expect_err("running -> requested");
    assert!(
        matches!(
            err,
            RegistryError::InvalidTransition {
                entity: "attempt",
                ..
            }
        ),
        "{err:?}"
    );
    finish(&j, &aid, AttemptPhase::Failed).await;
    let before = j.get_attempt(&aid).await.unwrap().unwrap();
    for to in [
        AttemptPhase::Completed,
        AttemptPhase::Running,
        AttemptPhase::Unknown,
        AttemptPhase::Cancelled,
    ] {
        let err = j
            .attempt_update(&aid, to, "", 99, "x", true, "e", "r", None)
            .await
            .expect_err("failed is a sink");
        assert!(matches!(err, RegistryError::InvalidTransition { .. }));
    }
    let after = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(after.phase, "FAILED");
    assert_eq!(
        after.last_seq, before.last_seq,
        "rejected write changed nothing"
    );
    assert_eq!(after.output, before.output);
    assert_eq!(after.ended_ms, before.ended_ms);

    // Session: settled -> only through a new attempt.
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Failed,
        "",
        "",
        0,
        Observation::Local,
    )
    .await
    .expect("created -> failed");
    let rev = j
        .get_agent_session(&sid)
        .await
        .unwrap()
        .unwrap()
        .registry_rev;
    for to in [
        ExecutionState::Running,
        ExecutionState::Completed,
        ExecutionState::Unknown,
        ExecutionState::Created,
    ] {
        let err = j
            .update_agent_session(
                &sid,
                &format!("{sid}-a1"),
                None,
                to,
                "",
                "",
                0,
                Observation::Executor,
            )
            .await
            .expect_err("failed -> x");
        assert!(
            matches!(
                err,
                RegistryError::InvalidTransition {
                    entity: "session",
                    ..
                }
            ),
            "{to:?}"
        );
    }
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    assert_eq!(s.status, "failed");
    assert_eq!(
        s.registry_rev, rev,
        "rejected transitions do not bump the revision"
    );
    // R2B F3: starting is reached only by opening an attempt, never by a bare write.
    let err = j
        .update_agent_session(
            &sid,
            &aid,
            None,
            ExecutionState::Starting,
            "",
            "",
            0,
            Observation::Local,
        )
        .await
        .expect_err("failed -> starting without a new attempt");
    assert!(
        matches!(err, RegistryError::InvalidTransition { .. }),
        "{err:?}"
    );
    assert_eq!(
        open(&j, &sid, 2, "req-reg-0004-b").await,
        OpenOutcome::Opened
    );
    assert_eq!(
        j.get_agent_session(&sid).await.unwrap().unwrap().status,
        "starting"
    );
    assert_eq!(
        j.get_agent_session(&sid)
            .await
            .unwrap()
            .unwrap()
            .registry_rev,
        rev + 1
    );

    // Unknown writer / unknown ids.
    let err = j
        .update_agent_session(
            "ses-nope",
            "ses-nope-a1",
            None,
            ExecutionState::Running,
            "",
            "",
            0,
            Observation::Local,
        )
        .await
        .expect_err("missing session");
    assert!(matches!(err, RegistryError::NotFound(_)));
}

/// Two writers race from `running`: both transitions are individually valid, but once one has
/// committed the other no longer is. Exactly one wins; the loser is rejected, not merged.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn racing_session_transitions_have_one_winner() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    for round in 0..5 {
        let sid = register(&j, 100 + round).await;
        finish(&j, &format!("{sid}-a1"), AttemptPhase::Running).await;
        j.update_agent_session(
            &sid,
            &format!("{sid}-a1"),
            None,
            ExecutionState::Running,
            "",
            "",
            0,
            Observation::Executor,
        )
        .await
        .expect("running");
        // R2A: a session only settles once its attempt has ended with evidence.
        finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
        let rev = j
            .get_agent_session(&sid)
            .await
            .unwrap()
            .unwrap()
            .registry_rev;
        let (a, b) = (j.clone(), j.clone());
        let (s1, s2) = (sid.clone(), sid.clone());
        let t1 = tokio::spawn(async move {
            a.update_agent_session(
                &s1,
                &format!("{s1}-a1"),
                None,
                ExecutionState::Completed,
                "",
                "",
                0,
                Observation::Executor,
            )
            .await
        });
        let t2 = tokio::spawn(async move {
            b.update_agent_session(
                &s2,
                &format!("{s2}-a1"),
                None,
                ExecutionState::Failed,
                "",
                "",
                0,
                Observation::Executor,
            )
            .await
        });
        let (r1, r2) = (t1.await.unwrap(), t2.await.unwrap());
        assert!(
            r1.is_ok() ^ r2.is_ok(),
            "exactly one winner: {r1:?} / {r2:?}"
        );
        let s = j.get_agent_session(&sid).await.unwrap().unwrap();
        assert_eq!(
            s.status, "completed",
            "the attempt COMPLETED: only that state can win"
        );
        assert!(r1.is_ok());
        assert_eq!(s.registry_rev, rev + 1, "one terminal write, not two");
        assert_eq!(s.connection_state, "none");
    }
}

/// Execution state, connection state and freshness are separate columns / derivations.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connection_state_is_separate_from_execution_state() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 5).await;
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    assert_eq!(
        (
            s.status.as_str(),
            s.connection_state.as_str(),
            s.last_observed_ms
        ),
        ("created", "none", 0)
    );
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Running).await;

    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Running,
        "",
        "",
        1,
        Observation::Executor,
    )
    .await
    .unwrap();
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    assert_eq!(
        (s.status.as_str(), s.connection_state.as_str()),
        ("running", "connected")
    );
    assert!(s.last_observed_ms > 0);
    let observed = s.last_observed_ms;

    // The Executor cannot be reached: execution state is NOT guessed, only the connection moves.
    j.record_observation(
        &sid,
        &format!("{sid}-a1"),
        None,
        Observation::ExecutorUnreachable,
    )
    .await
    .unwrap();
    let s = j.get_agent_session(&sid).await.unwrap().unwrap();
    assert_eq!(
        (s.status.as_str(), s.connection_state.as_str()),
        ("running", "unreachable")
    );
    assert_eq!(
        s.last_observed_ms, observed,
        "an unreachable probe is not an observation"
    );

    // Local writes keep the connection as it was; an ended session has no connection.
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Unknown).await;
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Unknown,
        "",
        "",
        0,
        Observation::Local,
    )
    .await
    .unwrap();
    assert_eq!(
        j.get_agent_session(&sid)
            .await
            .unwrap()
            .unwrap()
            .connection_state,
        "unreachable"
    );
    finish(&j, &format!("{sid}-a1"), AttemptPhase::Completed).await;
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Completed,
        "",
        "",
        0,
        Observation::Executor,
    )
    .await
    .unwrap();
    assert_eq!(
        j.get_agent_session(&sid)
            .await
            .unwrap()
            .unwrap()
            .connection_state,
        "none"
    );
}

/// The Executor generation is recorded once at dispatch and never silently rewritten; an ended
/// attempt is not touched by a late dispatch acknowledgement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn executor_generation_is_recorded_once_and_ended_attempts_are_frozen() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 6).await;
    let aid = format!("{sid}-a1");
    j.attempt_mark_dispatched(&aid, "exec-1", 1, 5, "")
        .await
        .unwrap();
    j.attempt_mark_dispatched(&aid, "exec-1", 1, 0, "")
        .await
        .unwrap(); // recovered: unknown epoch
    j.attempt_mark_dispatched(&aid, "exec-1", 1, 9, "")
        .await
        .unwrap(); // later epoch is not adopted
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!((a.executor_epoch, a.phase.as_str()), (5, "EXECUTING"));
    finish(&j, &aid, AttemptPhase::Completed).await;
    j.attempt_mark_dispatched(&aid, "exec-late", 2, 11, "")
        .await
        .unwrap();
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(
        (
            a.phase.as_str(),
            a.executor_session_id.as_str(),
            a.executor_epoch
        ),
        ("COMPLETED", "exec-1", 5)
    );
}

/// E04.05 T04, without chance: every caller has looked before any of them writes. `room` is what the
/// budget gives; `ws` says where each of them works. Returns how many got in. Each caller has a thread
/// of its own, because it blocks: a blocked worker of the runtime could be the one that has to run the
/// database driver.
async fn all_look_first(ws: &[&str], room: i64) -> i64 {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    let together = Arc::new(std::sync::Barrier::new(ws.len()));
    let mut tasks = Vec::new();
    for (i, ws) in ws.iter().enumerate() {
        let (sid, crid) = (format!("ses-b{i}"), format!("req-barrier-{i}"));
        let (aid, cmd) = (format!("ses-b{i}-a1"), format!("hq-ses-b{i}-a1"));
        let n = new_session(&sid, &crid, &aid, &cmd);
        let got = j.register_session_queued(&n, &Enqueue::default()).await;
        assert!(matches!(got, Ok(RegisterOutcome::Created)), "{got:?}");
        let place = Place {
            path: ws.to_string(),
            chain: Vec::new(),
        };
        let (j, together) = (Arc::clone(&j), Arc::clone(&together));
        let rt = tokio::runtime::Handle::current();
        let caller = async move {
            let first = std::sync::atomic::AtomicBool::new(true);
            let decide = |open: &[Holder], writers: &[WriterOut]| {
                if first.swap(false, Ordering::SeqCst) {
                    assert!(open.is_empty(), "somebody wrote already");
                    together.wait();
                }
                let held: i64 = open.iter().map(|h| h.res_cpu_milli).sum();
                let taken = writers.iter().any(|w| w.place().overlaps(&place));
                if taken || held + 100 > room * 100 {
                    return Err(vec![Reason {
                        code: "NO",
                        resource: "cpu",
                        needed: None,
                        available: None,
                    }]);
                }
                Ok(Reservation {
                    amounts: Amounts {
                        cpu_milli: 100,
                        memory_bytes: 1 + i as u64,
                        pids: 1,
                    },
                    policy_revision: "rp-t".into(),
                    executor_instance_id: "exi-t".into(),
                })
            };
            let got = j.admit_queued(&aid, &place, &decide).await.unwrap();
            (i, got == Admitted::Yes)
        };
        tasks.push(tokio::task::spawn_blocking(move || rt.block_on(caller)));
    }
    let mut won = Vec::new();
    for t in tasks {
        let (i, yes) = t.await.unwrap();
        won.extend(yes.then_some(1 + i as i64));
    }
    // What stands in the registry is exactly what the winners were given: nothing lost or doubled,
    // and a workspace for each share.
    let open = j.list_open_attempts().await.unwrap();
    let mut held: Vec<i64> = open.iter().map(|a| a.res_memory_bytes).collect();
    held.sort_unstable();
    won.sort_unstable();
    assert_eq!(held, won);
    assert!(open.iter().all(|a| a.res_cpu_milli == 100), "{open:?}");
    let mut writers = j.held_writers().await.unwrap();
    writers.sort_by_key(|w| w.generation);
    assert!(writers
        .windows(2)
        .all(|w| w[0].generation < w[1].generation));
    let of = |ids: Vec<&String>| {
        ids.into_iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        of(writers.iter().map(|w| &w.attempt_id).collect()),
        of(open.iter().map(|a| &a.attempt_id).collect())
    );
    assert_eq!(j.waiting().await.unwrap().len(), ws.len() - won.len());
    won.len() as i64
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn e0405_admissions_on_the_same_picture_never_exceed_the_budget() {
    assert_eq!(all_look_first(&["/w/a", "/w/b"], 1).await, 1);
    assert_eq!(
        all_look_first(&["/w/a", "/w/b", "/w/c", "/w/d"], 3).await,
        3
    );
    assert_eq!(all_look_first(&["/w/a", "/w/b", "/w/c"], 3).await, 3);
}

/// E04.04 T06, T08: the same for one place, and for places inside each other, with room for all.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn e0404_admissions_on_the_same_picture_give_a_workspace_to_one() {
    assert_eq!(all_look_first(&["/w/a", "/w/a", "/w/a"], 9).await, 1);
    assert_eq!(all_look_first(&["/w/a", "/w/a/in"], 9).await, 1);
    assert_eq!(all_look_first(&["/w/a", "/w/ab", "/w/a"], 9).await, 2);
}

/// The same without chance: one admission is complete between the look of another one and its write.
/// The late one looks again, and finds neither the room nor the place it saw.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0404_an_admission_decided_on_an_old_picture_is_decided_again() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    for i in 0..2 {
        let (sid, crid) = (format!("ses-o{i}"), format!("req-old-{i}"));
        let (aid, cmd) = (format!("ses-o{i}-a1"), format!("hq-ses-o{i}-a1"));
        let n = new_session(&sid, &crid, &aid, &cmd);
        j.register_session_queued(&n, &Enqueue::default())
            .await
            .unwrap();
    }
    let at = |path: &str| Place {
        path: path.into(),
        chain: Vec::new(),
    };
    let (looked, written) = (
        Arc::new(std::sync::Barrier::new(2)),
        Arc::new(std::sync::Barrier::new(2)),
    );
    let late = {
        let (j, looked, written) = (j.clone(), looked.clone(), written.clone());
        let (rt, place) = (tokio::runtime::Handle::current(), at("/w/a/in"));
        tokio::task::spawn_blocking(move || {
            let seen = std::sync::Mutex::new(Vec::new());
            let decide = |open: &[Holder], writers: &[WriterOut]| {
                let mut seen = seen.lock().unwrap();
                seen.push((open.len(), writers.len()));
                if seen.len() == 1 {
                    looked.wait();
                    written.wait();
                }
                if writers.iter().any(|w| w.place().overlaps(&place)) {
                    return Err(Vec::new());
                }
                Ok(Reservation::default())
            };
            let got = rt.block_on(j.admit_queued("ses-o0-a1", &place, &decide));
            (got.unwrap(), seen.into_inner().unwrap())
        })
    };
    let l = looked.clone();
    tokio::task::spawn_blocking(move || l.wait()).await.unwrap();
    let yes = |_: &[Holder], _: &[WriterOut]| Ok(Reservation::default());
    let got = j.admit_queued("ses-o1-a1", &at("/w/a"), &yes).await;
    tokio::task::spawn_blocking(move || written.wait())
        .await
        .unwrap();
    assert_eq!(got.unwrap(), Admitted::Yes);
    let (got, seen) = late.await.unwrap();
    assert_eq!(got, Admitted::No(Vec::new()));
    assert_eq!(seen, [(0, 0), (1, 1)]);
    let held = j.held_writers().await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].attempt_id, "ses-o1-a1");
}

/// E04.03 T18, T20: what may have been sent never goes back into the queue, not even while nobody
/// knows what came of it; it keeps what it holds, and is not sent a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0403_what_was_sent_is_not_queued_again() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let n = new_session("ses-s0", "req-sent-0", "ses-s0-a1", "hq-ses-s0-a1");
    j.register_session_queued(&n, &Enqueue::default())
        .await
        .unwrap();
    let place = Place {
        path: "/w/a".into(),
        chain: Vec::new(),
    };
    let yes = |_: &[Holder], _: &[WriterOut]| Ok(Reservation::default());
    let ledger = serde_json::json!({"ref": "led-x", "entries": 1, "head": "h"});
    let begin = || j.command_begin("hq-ses-s0-a1", &ledger);
    assert!(!begin().await.unwrap(), "it still waits");
    for _ in 0..2 {
        let got = j.admit_queued("ses-s0-a1", &place, &yes).await.unwrap();
        assert_eq!(got, Admitted::Yes);
        assert!(j.requeue_unsent("ses-s0-a1").await.unwrap());
        assert!(j.held_writers().await.unwrap().is_empty());
    }
    let got = j.admit_queued("ses-s0-a1", &place, &yes).await.unwrap();
    assert_eq!(got, Admitted::Yes);
    assert!(begin().await.unwrap());
    assert!(!j.requeue_unsent("ses-s0-a1").await.unwrap());
    assert!(j.waiting().await.unwrap().is_empty());
    assert_eq!(j.held_writers().await.unwrap().len(), 1);
    assert!(!begin().await.unwrap());
}
