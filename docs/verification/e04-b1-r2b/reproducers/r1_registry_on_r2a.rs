//! AHQ-E04.01 persistent session registry tests (real SurrealDB, no Executor, no runtime).
//!
//! These prove the registry itself: migration of E03-shaped data, persistence across a
//! connection loss and a SIGKILL of the database, the typed state machine as enforced by the
//! database write path, and the one-active-attempt guarantee under real concurrency. HTTP-level
//! behaviour (concurrent follow-ups, a single spawn, UNKNOWN blocking) is in `tests/sessions.rs`.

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

/// Evidence that really proves `phase` for this attempt (command id + Executor session match).
fn proof(a: &agent_hq_backend::session_store::AttemptOut, phase: AttemptPhase) -> TerminalEvidence {
    let clean = serde_json::json!({"status":"VerifiedCleanWithinSession","direct_child_reaped":true,
        "session_empty":true,"io_end_observed":true,"io_workers_joined":true,"escaped":[],"zombies":[]});
    TerminalEvidence {
        source: if phase == AttemptPhase::Cancelled {
            EvidenceSource::ExecutorCancel
        } else {
            EvidenceSource::ExecutorExit
        },
        command_id: a.command_id.clone(),
        executor_session_id: a.executor_session_id.clone(),
        reason: format!("test_{phase}"),
        exit: Some(serde_json::json!({"success": phase != AttemptPhase::Failed, "code": 0})),
        report: if phase == AttemptPhase::Cancelled {
            Some(clean)
        } else {
            None
        },
    }
}

/// Move an attempt to `phase`; an ended phase gets matching terminal evidence (after the attempt
/// has been dispatched to a fake Executor session, as in the real flow).
async fn finish(j: &Journal, aid: &str, phase: AttemptPhase) {
    let ev = if phase.is_ended() {
        let mut a = j.get_attempt(aid).await.unwrap().expect("attempt");
        if a.executor_session_id.is_empty() {
            j.attempt_mark_dispatched(aid, "exec-test-1", 1, 1)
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
    let a = j.attempt_update(&aid, AttemptPhase::Executing, "", 0, "", false, "", "", None).await;
    eprintln!("R3 session running->starting={s:?} attempt running->executing={a:?}");
    assert!(s.is_err() && a.is_err(), "RUNNING regressed without a new attempt");
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_open_attempt_for_nonexistent_session() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    let r = open(&j, "ses-ghost", 1, "req-ghost-0001").await;
    eprintln!("R8 open_attempt(ghost)={r:?} claim={:?}", j.active_claim("ses-ghost").await.unwrap().is_some());
    assert_ne!(r, OpenOutcome::Opened, "orphan attempt + claim created for a session that does not exist");
}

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

