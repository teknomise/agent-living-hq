//! AHQ-E04-B1-R2A cancellation safety and active-claim integrity (real SurrealDB, no Executor).
//!
//! F1: CANCEL_UNVERIFIED / UNKNOWN are unresolved, keep the active claim and block new execution
//!     (also after a database kill, with the claim missing, and after migrating legacy rows).
//! F8: an attempt only ends with terminal evidence that matches THIS attempt and proves the end.
//! Process-level behaviour (a real descendant surviving a cancel) is in `tests/sessions.rs` (r2a_*).

use agent_hq_backend::journal::Journal;
use agent_hq_backend::session_state::{
    AttemptPhase, EvidenceSource, ExecutionState, RegistryError, TerminalEvidence,
};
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

// =============================================================================================
// R2A tests
// =============================================================================================

/// Dispatch the first attempt to a fake Executor session and return its attempt id.
async fn dispatched(j: &Journal, sid: &str) -> String {
    let aid = format!("{sid}-a1");
    j.attempt_mark_dispatched(&aid, &format!("exec-{sid}"), 1, 1, "")
        .await
        .expect("dispatch");
    aid
}

/// What the cancel route writes when the Executor could not prove the boundary empty.
async fn cancel_unverified(j: &Journal, sid: &str, aid: &str) {
    j.attempt_update(
        aid,
        AttemptPhase::CancelUnverified,
        "",
        0,
        "out",
        false,
        "{}",
        r#"{"status":"EscapeDetected","escaped":[4242]}"#,
        None,
    )
    .await
    .expect("attempt cancel_unverified");
    j.update_agent_session(
        sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::CancelUnverified,
        "",
        "",
        0,
        Observation::Executor,
    )
    .await
    .expect("session cancel_unverified");
}

fn evidence(
    a: &agent_hq_backend::session_store::AttemptOut,
    source: EvidenceSource,
) -> TerminalEvidence {
    TerminalEvidence {
        source,
        command_id: a.command_id.clone(),
        executor_session_id: a.executor_session_id.clone(),
        executor_instance_id: a.executor_instance_id.clone(),
        reason: "test".into(),
        exit: Some(serde_json::json!({"success": true, "code": 0})),
        // A cancel always brings its own report; the tests for it say which.
        report: (source == EvidenceSource::ExecutorExit).then(clean_report),
    }
}

fn clean_report() -> serde_json::Value {
    serde_json::json!({"status":"VerifiedCleanWithinSession","direct_child_reaped":true,
        "session_empty":true,"io_end_observed":true,"io_workers_joined":true,
        "subtree_verified":true,"unattributed":[],"escaped":[],"zombies":[]})
}

async fn end(
    j: &Journal,
    aid: &str,
    to: AttemptPhase,
    ev: Option<&TerminalEvidence>,
) -> Result<(), RegistryError> {
    j.attempt_update(aid, to, "", 0, "out", false, "", "", ev)
        .await
}

async fn assert_blocked(j: &Journal, sid: &str, no: i64, crid: &str) {
    let got = open(j, sid, no, crid).await;
    assert!(
        matches!(got, OpenOutcome::Unresolved | OpenOutcome::ActiveAttempt),
        "a new attempt was opened next to an unresolved one: {got:?}"
    );
}

/// T01: CANCEL_UNVERIFIED is unresolved: not ended, `ended_ms` not auto-filled, claim kept,
/// still listed for reconciliation, and the session cannot settle next to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_cancel_unverified_keeps_the_claim_and_is_not_ended() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 1).await;
    let aid = dispatched(&j, &sid).await;
    cancel_unverified(&j, &sid, &aid).await;

    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(a.phase, "CANCEL_UNVERIFIED");
    assert_eq!(a.ended_ms, 0, "ended_ms must not be auto-filled");
    assert!(!a.attempt_phase().is_ended());
    let claim = j.active_claim(&sid).await.unwrap().expect("claim kept");
    assert_eq!(claim.attempt_id, aid);
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 1);
    assert_eq!(
        j.get_agent_session(&sid).await.unwrap().unwrap().status,
        "cancel_unverified"
    );
    // The session cannot be settled, nor sent to `starting`, while the attempt is unresolved.
    for to in [
        ExecutionState::Cancelled,
        ExecutionState::Completed,
        ExecutionState::Failed,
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
                Observation::Local,
            )
            .await
            .expect_err("settle next to unresolved attempt");
        assert!(
            matches!(
                err,
                RegistryError::Unresolved(_) | RegistryError::InvalidTransition { .. }
            ),
            "{err:?}"
        );
    }
    let err = j
        .update_agent_session(
            &sid,
            &format!("{sid}-a1"),
            None,
            ExecutionState::Starting,
            "",
            "",
            0,
            Observation::Local,
        )
        .await
        .expect_err("cancel_unverified -> starting");
    assert!(
        matches!(err, RegistryError::InvalidTransition { .. }),
        "{err:?}"
    );
    assert_blocked(&j, &sid, 2, "req-t01-0001").await;
    assert_eq!(j.list_attempts(&sid).await.unwrap().len(), 1);
}

/// T03 (registry level): 8 concurrent follow-ups on an unresolved session — all refused, no
/// attempt created, repeated to shake out races.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t03_concurrent_followups_on_an_unresolved_session_are_all_refused() {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    for round in 0..6u32 {
        let sid = register(&j, 10 + round).await;
        let aid = dispatched(&j, &sid).await;
        if round % 2 == 0 {
            cancel_unverified(&j, &sid, &aid).await;
        } else {
            j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
                .await
                .expect("unknown");
        }
        let mut tasks = Vec::new();
        for i in 0..8 {
            let (j, sid) = (j.clone(), sid.clone());
            tasks.push(tokio::spawn(async move {
                open(&j, &sid, 2 + (i % 3), &format!("req-t03-{round}-{i:02}")).await
            }));
        }
        for t in tasks {
            let r = t.await.expect("join");
            assert!(
                matches!(r, OpenOutcome::Unresolved | OpenOutcome::ActiveAttempt),
                "round {round}: {r:?}"
            );
        }
        assert_eq!(
            j.list_attempts(&sid).await.unwrap().len(),
            1,
            "round {round}"
        );
        assert!(j.active_claim(&sid).await.unwrap().is_some());
    }
}

/// T05: the protection survives a SIGKILL of the database (no clean shutdown).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_protection_survives_database_kill() {
    let mut db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let cu = register(&j, 20).await;
    let cu_aid = dispatched(&j, &cu).await;
    cancel_unverified(&j, &cu, &cu_aid).await;
    let unk = register(&j, 21).await;
    let unk_aid = dispatched(&j, &unk).await;
    j.attempt_update(
        &unk_aid,
        AttemptPhase::Unknown,
        "",
        0,
        "",
        false,
        "",
        "",
        None,
    )
    .await
    .unwrap();
    drop(j);

    db.kill_and_restart().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate after restart");
    for (sid, aid) in [(&cu, &cu_aid), (&unk, &unk_aid)] {
        assert_eq!(j.active_claim(sid).await.unwrap().unwrap().attempt_id, *aid);
        assert_blocked(&j, sid, 2, &format!("req-t05-{sid}")).await;
        assert_eq!(j.list_attempts(sid).await.unwrap().len(), 1);
    }
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 2);
}

/// T07: UNKNOWN / CANCEL_UNVERIFIED never end without terminal evidence, and a missing claim
/// is not permission (the registry refuses on the unresolved attempt itself).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_unknown_without_terminal_evidence_keeps_the_claim() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 30).await;
    let aid = dispatched(&j, &sid).await;
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
        .await
        .unwrap();
    for to in [
        AttemptPhase::Completed,
        AttemptPhase::Failed,
        AttemptPhase::Cancelled,
    ] {
        let err = end(&j, &aid, to, None).await.expect_err("no evidence");
        assert!(
            matches!(err, RegistryError::EvidenceRejected(_)),
            "{to}: {err:?}"
        );
    }
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!((a.phase.as_str(), a.ended_ms), ("UNKNOWN", 0));
    assert!(j.active_claim(&sid).await.unwrap().is_some());

    // Missing claim in inconsistent data is NOT permission to start another execution.
    db.raw()
        .await
        .query("DELETE session_active_attempt WHERE sid = $sid;")
        .bind(("sid", sid.clone()))
        .await
        .unwrap()
        .check()
        .unwrap();
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    assert_eq!(
        open(&j, &sid, 2, "req-t07-noclaim").await,
        OpenOutcome::Unresolved
    );
    assert_eq!(j.list_attempts(&sid).await.unwrap().len(), 1);
}

/// T08: UNKNOWN -> COMPLETED/FAILED needs evidence that matches the attempt and proves the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_unknown_to_terminal_rejects_missing_wrong_or_weak_evidence() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 40).await;
    let aid = dispatched(&j, &sid).await;
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
        .await
        .unwrap();
    let a = j.get_attempt(&aid).await.unwrap().unwrap();

    let mut bad: Vec<(&str, TerminalEvidence)> = Vec::new();
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.command_id = "hq-other-command".into();
    bad.push(("other command", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.executor_session_id = "exec-someone-else".into();
    bad.push(("other executor session", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.executor_session_id = String::new();
    bad.push(("no executor session", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.exit = None;
    bad.push(("no exit / report", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.exit = Some(serde_json::json!({"code": 0}));
    bad.push(("exit without success flag", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.exit = Some(serde_json::json!({"success": false, "code": 1}));
    bad.push(("failed exit cannot prove COMPLETED", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.reason = "  ".into();
    bad.push(("no reason", e));
    let mut e = evidence(&a, EvidenceSource::ExecutorExit);
    e.report = Some(serde_json::json!({"status":"EscapeDetected","escaped":[7]}));
    bad.push(("report says a descendant escaped", e));
    let e = evidence(&a, EvidenceSource::LedgerAbsent);
    bad.push((
        "never-ran evidence for an attempt that has an executor session",
        e,
    ));
    for (why, ev) in &bad {
        let err = end(&j, &aid, AttemptPhase::Completed, Some(ev))
            .await
            .expect_err(why);
        assert!(
            matches!(err, RegistryError::EvidenceRejected(_)),
            "{why}: {err:?}"
        );
    }
    let a2 = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!((a2.phase.as_str(), a2.ended_ms), ("UNKNOWN", 0));
    assert!(j.active_claim(&sid).await.unwrap().is_some());
    assert_blocked(&j, &sid, 2, "req-t08-0001").await;
}

/// T09: CANCEL_UNVERIFIED -> CANCELLED needs a cancel report proving the WHOLE boundary empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t09_cancel_unverified_to_cancelled_needs_valid_cancel_evidence() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 50).await;
    let aid = dispatched(&j, &sid).await;
    cancel_unverified(&j, &sid, &aid).await;
    let a = j.get_attempt(&aid).await.unwrap().unwrap();

    // no evidence / an exit instead of a cancel report / each way a report can fall short
    let err = end(&j, &aid, AttemptPhase::Cancelled, None)
        .await
        .unwrap_err();
    assert!(matches!(err, RegistryError::EvidenceRejected(_)), "{err:?}");
    let err = end(
        &j,
        &aid,
        AttemptPhase::Cancelled,
        Some(&evidence(&a, EvidenceSource::ExecutorExit)),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RegistryError::EvidenceRejected(_)), "{err:?}");
    let mut variants: Vec<(&str, serde_json::Value)> = Vec::new();
    for key in [
        "direct_child_reaped",
        "session_empty",
        "io_end_observed",
        "io_workers_joined",
    ] {
        let mut r = clean_report();
        r[key] = serde_json::json!(false);
        variants.push((key, r));
    }
    let mut r = clean_report();
    r["escaped"] = serde_json::json!([4242]);
    variants.push(("escaped", r));
    let mut r = clean_report();
    r["zombies"] = serde_json::json!([4243]);
    variants.push(("zombies", r));
    let mut r = clean_report();
    r["status"] = serde_json::json!("CleanupIncomplete");
    variants.push(("status", r));
    let mut r = clean_report();
    r.as_object_mut().unwrap().remove("escaped");
    variants.push(("escaped missing", r));
    for (why, report) in variants {
        let mut ev = evidence(&a, EvidenceSource::ExecutorCancel);
        ev.report = Some(report);
        let err = end(&j, &aid, AttemptPhase::Cancelled, Some(&ev))
            .await
            .expect_err(why);
        assert!(
            matches!(err, RegistryError::EvidenceRejected(_)),
            "{why}: {err:?}"
        );
    }
    // COMPLETED / FAILED / UNKNOWN / RUNNING are not ways out of CANCEL_UNVERIFIED either.
    for to in [
        AttemptPhase::Completed,
        AttemptPhase::Failed,
        AttemptPhase::Unknown,
        AttemptPhase::Running,
    ] {
        let err = end(
            &j,
            &aid,
            to,
            Some(&evidence(&a, EvidenceSource::ExecutorExit)),
        )
        .await
        .expect_err("only CANCELLED resolves it");
        assert!(
            matches!(err, RegistryError::InvalidTransition { .. }),
            "{to}: {err:?}"
        );
    }
    let still = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(
        (still.phase.as_str(), still.ended_ms),
        ("CANCEL_UNVERIFIED", 0)
    );
    assert!(j.active_claim(&sid).await.unwrap().is_some());

    // The proper proof resolves it.
    let mut ev = evidence(&a, EvidenceSource::ExecutorCancel);
    ev.report = Some(clean_report());
    end(&j, &aid, AttemptPhase::Cancelled, Some(&ev))
        .await
        .expect("verified");
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    j.update_agent_session(
        &sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Cancelled,
        "",
        "",
        0,
        Observation::Executor,
    )
    .await
    .expect("session settles after the attempt ended");
    assert_eq!(
        open(&j, &sid, 2, "req-t09-after").await,
        OpenOutcome::Opened
    );
}

/// T10: valid, matching evidence releases the claim exactly once; replay changes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_valid_evidence_releases_the_claim_exactly_once() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 60).await;
    let aid = dispatched(&j, &sid).await;
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
        .await
        .unwrap();
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    let ev = evidence(&a, EvidenceSource::ExecutorExit);
    end(&j, &aid, AttemptPhase::Completed, Some(&ev))
        .await
        .expect("valid evidence");
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    let done = j.get_attempt(&aid).await.unwrap().unwrap();
    assert!(done.ended_ms > 0);
    // traceable reason is stored when the Executor sent no report of its own
    assert!(
        done.report_json.contains("terminal_evidence"),
        "{}",
        done.report_json
    );
    // the next attempt takes a NEW claim; replaying the old evidence must not release it
    assert_eq!(open(&j, &sid, 2, "req-t10-next").await, OpenOutcome::Opened);
    let next_claim = j.active_claim(&sid).await.unwrap().unwrap();
    end(&j, &aid, AttemptPhase::Completed, Some(&ev))
        .await
        .expect("idempotent replay");
    assert_eq!(
        j.active_claim(&sid).await.unwrap().unwrap().attempt_id,
        next_claim.attempt_id
    );
    assert_eq!(
        j.get_attempt(&aid).await.unwrap().unwrap().ended_ms,
        done.ended_ms
    );
}

/// T11: evidence produced for a previous attempt cannot finish (or release the claim of) a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_evidence_from_a_previous_attempt_cannot_finish_a_new_attempt() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 70).await;
    let a1 = dispatched(&j, &sid).await;
    let first = j.get_attempt(&a1).await.unwrap().unwrap();
    let old_exit = evidence(&first, EvidenceSource::ExecutorExit);
    let mut old_cancel = evidence(&first, EvidenceSource::ExecutorCancel);
    old_cancel.report = Some(clean_report());
    end(&j, &a1, AttemptPhase::Completed, Some(&old_exit))
        .await
        .unwrap();
    assert_eq!(open(&j, &sid, 2, "req-t11-next").await, OpenOutcome::Opened);
    let a2 = format!("{sid}-a2");
    j.attempt_mark_dispatched(&a2, "exec-second", 2, 1, "")
        .await
        .unwrap();
    for (why, to, ev) in [
        ("old exit", AttemptPhase::Completed, &old_exit),
        ("old exit as failure", AttemptPhase::Failed, &old_exit),
        ("old cancel report", AttemptPhase::Cancelled, &old_cancel),
    ] {
        let err = end(&j, &a2, to, Some(ev)).await.expect_err(why);
        assert!(
            matches!(err, RegistryError::EvidenceRejected(_)),
            "{why}: {err:?}"
        );
    }
    let still = j.get_attempt(&a2).await.unwrap().unwrap();
    assert_eq!(still.ended_ms, 0);
    assert_eq!(j.active_claim(&sid).await.unwrap().unwrap().attempt_id, a2);
}

/// T15: attempts that provably never ran resolve safely; ambiguous ones do not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_provably_pre_spawn_failures_resolve_and_ambiguous_ones_do_not() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");

    // (a) the Executor refused with a code that is issued before any process exists
    let sid = register(&j, 80).await;
    let aid = format!("{sid}-a1");
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    let mut rejected = TerminalEvidence {
        source: EvidenceSource::DispatchRejected,
        command_id: a.command_id.clone(),
        executor_session_id: String::new(),
        executor_instance_id: String::new(),
        reason: "ACK_LOST".into(),
        exit: None,
        report: None,
    };
    for ambiguous in ["ACK_LOST", "LEDGER_ERROR", "EXECUTOR_ERROR", ""] {
        rejected.reason = ambiguous.into();
        let err = end(&j, &aid, AttemptPhase::Failed, Some(&rejected))
            .await
            .unwrap_err();
        assert!(
            matches!(err, RegistryError::EvidenceRejected(_)),
            "{ambiguous}: {err:?}"
        );
    }
    assert!(
        j.active_claim(&sid).await.unwrap().is_some(),
        "ambiguous refusals keep the claim"
    );
    rejected.reason = "FORBIDDEN".into();
    end(&j, &aid, AttemptPhase::Failed, Some(&rejected))
        .await
        .expect("provably never ran");
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    assert_eq!(open(&j, &sid, 2, "req-t15-a").await, OpenOutcome::Opened);

    // (b) ledger absence, only after the grace window
    let sid = register(&j, 81).await;
    let aid = format!("{sid}-a1");
    j.attempt_update(&aid, AttemptPhase::Unknown, "", 0, "", false, "", "", None)
        .await
        .unwrap();
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    let absent = TerminalEvidence {
        source: EvidenceSource::LedgerAbsent,
        command_id: a.command_id.clone(),
        executor_session_id: String::new(),
        executor_instance_id: String::new(),
        reason: "NOT_FOUND".into(),
        exit: None,
        report: None,
    };
    let err = end(&j, &aid, AttemptPhase::Failed, Some(&absent))
        .await
        .unwrap_err();
    assert!(
        matches!(err, RegistryError::EvidenceRejected(_)),
        "inside the grace window: {err:?}"
    );
    db.raw()
        .await
        .query(
            "UPDATE execution_attempt SET started_ms = started_ms - 120000 WHERE attempt_id = $a;",
        )
        .bind(("a", aid.clone()))
        .await
        .unwrap()
        .check()
        .unwrap();
    end(&j, &aid, AttemptPhase::Failed, Some(&absent))
        .await
        .expect("after the grace window");
    assert!(j.active_claim(&sid).await.unwrap().is_none());

    // (c) never-ran evidence is refused once an Executor session was recorded
    let sid = register(&j, 82).await;
    let aid = dispatched(&j, &sid).await;
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    let mut late = absent.clone();
    late.command_id = a.command_id.clone();
    db.raw()
        .await
        .query(
            "UPDATE execution_attempt SET started_ms = started_ms - 120000 WHERE attempt_id = $a;",
        )
        .bind(("a", aid.clone()))
        .await
        .unwrap()
        .check()
        .unwrap();
    let err = end(&j, &aid, AttemptPhase::Failed, Some(&late))
        .await
        .unwrap_err();
    assert!(matches!(err, RegistryError::EvidenceRejected(_)), "{err:?}");
    assert!(j.active_claim(&sid).await.unwrap().is_some());
}

/// T17: an unresolved session does not affect other sessions or the registry.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_two_sessions_are_independent() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let blocked = register(&j, 90).await;
    let b_aid = dispatched(&j, &blocked).await;
    cancel_unverified(&j, &blocked, &b_aid).await;
    let other = register(&j, 91).await;
    let o_aid = dispatched(&j, &other).await;
    finish(&j, &o_aid, AttemptPhase::Completed).await;
    j.update_agent_session(
        &other,
        &format!("{other}-a1"),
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
        open(&j, &other, 2, "req-t17-other").await,
        OpenOutcome::Opened
    );
    assert_blocked(&j, &blocked, 2, "req-t17-blocked").await;
    // new sessions can still be registered, and the registry lists both
    let third = register(&j, 92).await;
    assert!(j.active_claim(&third).await.unwrap().is_some());
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 3);
}

// ----------------------------------------------------------------------------- migration

/// Re-run the (idempotent) migration the way a Control Plane restart does, after pretending
/// version 5 was never recorded — i.e. the database "already recorded v4 as done".
async fn remigrate_from_v4(db: &Db, j: &Journal) {
    db.raw()
        .await
        .query("DELETE schema_version WHERE version = 5;")
        .await
        .unwrap()
        .check()
        .unwrap();
    j.migrate().await.expect("re-migrate");
}

async fn raw_exec(db: &Db, sql: &str, binds: Vec<(&'static str, String)>) {
    let client = db.raw().await;
    let mut q = client.query(sql.to_string());
    for (k, v) in binds {
        q = q.bind((k, v));
    }
    q.await.unwrap().check().unwrap();
}

/// T12: legacy shapes (E03/E04.01 treated CANCEL_UNVERIFIED as ended and released its claim).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_legacy_ambiguous_attempts_do_not_open_new_execution_after_migration() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");

    // (a) CANCEL_UNVERIFIED with ended_ms > 0 and no claim
    let a = register(&j, 100).await;
    let a_aid = dispatched(&j, &a).await;
    cancel_unverified(&j, &a, &a_aid).await;
    raw_exec(
        &db,
        "UPDATE execution_attempt SET ended_ms = 1234567 WHERE attempt_id = $a; \
         DELETE session_active_attempt WHERE sid = $s;",
        vec![("a", a_aid.clone()), ("s", a.clone())],
    )
    .await;

    // (b) UNKNOWN with contradictory final info and no claim
    let b = register(&j, 101).await;
    let b_aid = dispatched(&j, &b).await;
    j.attempt_update(
        &b_aid,
        AttemptPhase::Unknown,
        "",
        0,
        "",
        false,
        "",
        "",
        None,
    )
    .await
    .unwrap();
    raw_exec(
        &db,
        "UPDATE execution_attempt SET ended_ms = 7654321, exit_json = '{\"success\":true}' \
         WHERE attempt_id = $a; DELETE session_active_attempt WHERE sid = $s;",
        vec![("a", b_aid.clone()), ("s", b.clone())],
    )
    .await;

    // (c) the claim points to a different attempt than the unresolved one
    let c = register(&j, 102).await;
    let c_a1 = dispatched(&j, &c).await;
    j.attempt_update(&c_a1, AttemptPhase::Running, "", 0, "", false, "", "", None)
        .await
        .unwrap();
    raw_exec(
        &db,
        "CREATE execution_attempt SET attempt_id=$a2, sid=$s, attempt_no=2, executor_session_id='', \
         command_id='hq-c-a2', client_request_id='req-legacy-c2', prompt='p', phase='RUNNING', \
         native_session_id='', started_ms=1, ended_ms=0, last_seq=0, output='', \
         output_truncated=false, exit_json='', report_json='', spawn_count=0, executor_epoch=0;",
        vec![("a2", format!("{c}-a2")), ("s", c.clone())],
    )
    .await;

    // (d) an old ambiguous attempt that already has a follow-up (the E04.01 leak)
    let d = register(&j, 103).await;
    let d_a1 = dispatched(&j, &d).await;
    cancel_unverified(&j, &d, &d_a1).await;
    raw_exec(
        &db,
        "UPDATE execution_attempt SET ended_ms = 5555 WHERE attempt_id = $a; \
         DELETE session_active_attempt WHERE sid = $s; \
         CREATE execution_attempt SET attempt_id=$a2, sid=$s, attempt_no=2, executor_session_id='x', \
         command_id='hq-d-a2', client_request_id='req-legacy-d2', prompt='p', phase='COMPLETED', \
         native_session_id='', started_ms=2, ended_ms=9, last_seq=0, output='', \
         output_truncated=false, exit_json='', report_json='', spawn_count=1, executor_epoch=1;",
        vec![
            ("a", d_a1.clone()),
            ("s", d.clone()),
            ("a2", format!("{d}-a2")),
        ],
    )
    .await;

    // (e) a claim that points at an attempt that has ended
    let e = register(&j, 104).await;
    let e_aid = dispatched(&j, &e).await;
    finish(&j, &e_aid, AttemptPhase::Completed).await;
    raw_exec(
        &db,
        "CREATE session_active_attempt SET sid=$s, attempt_id=$a, attempt_no=1, claimed_ms=1;",
        vec![("s", e.clone()), ("a", e_aid.clone())],
    )
    .await;

    remigrate_from_v4(&db, &j).await;

    // (a)
    assert_eq!(
        j.active_claim(&a)
            .await
            .unwrap()
            .expect("claim restored")
            .attempt_id,
        a_aid
    );
    assert_eq!(j.get_attempt(&a_aid).await.unwrap().unwrap().ended_ms, 0);
    assert_eq!(open(&j, &a, 2, "req-t12-a").await, OpenOutcome::Unresolved);
    let diags = j.list_diagnostics(&a).await.unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d.code == "legacy_cancel_unverified_ended_reset"),
        "{diags:?}"
    );
    // the old end timestamp is kept, not deleted
    let mut resp = db
        .raw()
        .await
        .query("SELECT VALUE legacy_ended_ms FROM execution_attempt WHERE attempt_id = $a;")
        .bind(("a", a_aid.clone()))
        .await
        .unwrap();
    let kept: Vec<Option<i64>> = resp.take(0).unwrap();
    assert_eq!(kept, vec![Some(1_234_567)]);
    // (b)
    assert_eq!(
        j.active_claim(&b).await.unwrap().expect("claim").attempt_id,
        b_aid
    );
    let bb = j.get_attempt(&b_aid).await.unwrap().unwrap();
    assert_eq!(
        (bb.phase.as_str(), bb.ended_ms),
        ("UNKNOWN", 0),
        "the phase wins over ended_ms"
    );
    assert_eq!(open(&j, &b, 2, "req-t12-b").await, OpenOutcome::Unresolved);
    assert!(j
        .list_diagnostics(&b)
        .await
        .unwrap()
        .iter()
        .any(|d| d.code == "contradictory_final_info_reset"));
    // (c) the claim is NOT swapped; the contradiction is flagged; the session stays blocked
    let c_claim = j.active_claim(&c).await.unwrap().expect("claim kept");
    assert_eq!(c_claim.attempt_id, format!("{c}-a1"));
    assert!(j
        .list_diagnostics(&c)
        .await
        .unwrap()
        .iter()
        .any(|d| d.code == "unresolved_attempt_without_claim"));
    assert_blocked(&j, &c, 3, "req-t12-c").await;
    assert_eq!(
        j.list_attempts(&c).await.unwrap().len(),
        2,
        "no attempt deleted"
    );
    // (d) the old ambiguous attempt holds the claim again although a follow-up exists
    assert_eq!(
        j.active_claim(&d).await.unwrap().expect("claim").attempt_id,
        d_a1
    );
    assert_blocked(&j, &d, 3, "req-t12-d").await;
    assert_eq!(j.list_attempts(&d).await.unwrap().len(), 2, "history kept");
    // (e) stale claim of an ended attempt is released, with a diagnostic
    assert!(j.active_claim(&e).await.unwrap().is_none());
    assert_eq!(open(&j, &e, 2, "req-t12-e").await, OpenOutcome::Opened);
    assert!(j
        .list_diagnostics(&e)
        .await
        .unwrap()
        .iter()
        .any(|d| d.code == "stale_claim_released"));
}

type Snapshot = (
    String,
    i64,
    Option<(String, i64)>,
    Vec<(String, i64)>,
    usize,
);

async fn snapshot(j: &Journal, sid: &str, aid: &str) -> Snapshot {
    let a = j.get_attempt(aid).await.unwrap().unwrap();
    (
        a.phase,
        a.ended_ms,
        j.active_claim(sid)
            .await
            .unwrap()
            .map(|c| (c.attempt_id, c.claimed_ms)),
        j.list_diagnostics(sid)
            .await
            .unwrap()
            .iter()
            .map(|d| (d.code.clone(), d.created_ms))
            .collect(),
        j.list_attempts(sid).await.unwrap().len(),
    )
}

/// T13: repeating the migration changes nothing (no duplicate claim, diagnostic or history loss).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t13_repeated_migration_is_idempotent() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.expect("migrate");
    let sid = register(&j, 110).await;
    let aid = dispatched(&j, &sid).await;
    cancel_unverified(&j, &sid, &aid).await;
    raw_exec(
        &db,
        "UPDATE execution_attempt SET ended_ms = 99 WHERE attempt_id = $a; \
         DELETE session_active_attempt WHERE sid = $s;",
        vec![("a", aid.clone()), ("s", sid.clone())],
    )
    .await;
    remigrate_from_v4(&db, &j).await;
    let first = snapshot(&j, &sid, &aid).await;
    for _ in 0..3 {
        remigrate_from_v4(&db, &j).await;
        assert_eq!(
            snapshot(&j, &sid, &aid).await,
            first,
            "migration must be idempotent"
        );
    }
    assert_eq!(first.2.as_ref().map(|c| c.0.as_str()), Some(aid.as_str()));
    assert_eq!(first.3.len(), 1, "one diagnostic, not one per run");
}
