//! AHQ-E04-B1-R2B registry integrity (real SurrealDB; no Executor, no runtime): attempt-bound state
//! (F3), atomic session + attempt + claim (F4), Executor instance binding (F2, registry half) and
//! referential integrity / revision control (F10).
//!
//! Faults are injected in the DATABASE (a field assertion or event that makes a later statement of
//! the transaction fail), so the production code runs unmodified. Executor- and HTTP-level tests
//! are `r2b_*` in `tests/sessions.rs` and `tests/executor_identity.rs`.

mod support;

use agent_hq_backend::journal::Journal;
use agent_hq_backend::session_state::{
    AttemptPhase, EvidenceSource, ExecutionState, RegistryError, TerminalEvidence, ATTEMPT_PHASES,
};
use agent_hq_backend::session_store::{
    AttemptReport, NewAttempt, NewSession, Observation, OpenOutcome, RegisterOutcome, Reporter,
};
use std::sync::Arc;
use support::Db;

const X1: &str = "exi-one";
const X2: &str = "exi-two";

async fn setup() -> (Db, Arc<Journal>) {
    let db = Db::start().await;
    let j = Arc::new(db.journal().await);
    j.migrate().await.expect("migrate");
    (db, j)
}

async fn sql(db: &Db, q: &str) {
    db.raw()
        .await
        .query(q.to_string())
        .await
        .expect("send")
        .check()
        .unwrap_or_else(|e| panic!("{q}: {e}"));
}

async fn register(j: &Journal, n: u32) -> String {
    let sid = format!("ses-int{n:04}");
    let (aid, cmd, crid) = (
        format!("{sid}-a1"),
        format!("hq-{sid}-a1"),
        format!("req-{sid}-1"),
    );
    let r = j
        .register_session(&NewSession {
            sid: &sid,
            owner: "owner",
            client_request_id: &crid,
            workspace_id: "ws-1",
            workspace_name: "proj",
            title: "t",
            prompt: "p",
            attempt_id: &aid,
            command_id: &cmd,
            work_context_json: "",
            scope: None,
            acceptance: None,
            profile_principal: "owner",
            profile_revision: 1,
        })
        .await
        .expect("register");
    assert!(matches!(r, RegisterOutcome::Created));
    sid
}

async fn try_open(
    j: &Journal,
    sid: &str,
    no: i64,
    crid: &str,
) -> Result<OpenOutcome, RegistryError> {
    j.open_attempt(&NewAttempt {
        attempt_id: &format!("{sid}-a{no}"),
        sid,
        attempt_no: no,
        command_id: &format!("hq-{sid}-a{no}"),
        client_request_id: crid,
        prompt: "p",
        native_session_id: "ses_n",
    })
    .await
}

/// Dispatch attempt `no` to Executor session `exec-<sid>-<no>` of `instance`.
async fn ack(j: &Journal, sid: &str, no: i64, instance: &str) -> String {
    let aid = format!("{sid}-a{no}");
    j.attempt_mark_dispatched(&aid, &format!("exec-{sid}-{no}"), 1, 1, instance)
        .await
        .expect("ack");
    aid
}

/// A report as the watcher of attempt `no` would send it: `instance` answers about its own process.
async fn report(
    j: &Journal,
    sid: &str,
    no: i64,
    instance: &str,
    to: AttemptPhase,
    seq: i64,
    basis_rev: Option<i64>,
) -> Result<(), RegistryError> {
    let esid = format!("exec-{sid}-{no}");
    let ev = TerminalEvidence {
        source: if to == AttemptPhase::Cancelled {
            EvidenceSource::ExecutorCancel
        } else {
            EvidenceSource::ExecutorExit
        },
        command_id: format!("hq-{sid}-a{no}"),
        executor_session_id: esid.clone(),
        executor_instance_id: instance.into(),
        reason: "test".into(),
        exit: Some(serde_json::json!({"success": to != AttemptPhase::Failed, "code": 0})),
        report: Some(
            serde_json::json!({"status":"VerifiedCleanWithinSession","direct_child_reaped":true,
                "session_empty":true,"io_end_observed":true,"io_workers_joined":true,
                "subtree_verified":true,"unattributed":[],"escaped":[],"zombies":[]}),
        ),
    };
    j.apply_report(&AttemptReport {
        attempt_id: &format!("{sid}-a{no}"),
        to,
        reporter: Some(Reporter {
            executor_session_id: &esid,
            instance_id: instance,
            spawn_instance_id: instance,
        }),
        basis_rev,
        native_session_id: "",
        model: "",
        last_seq: seq,
        output: "",
        output_truncated: false,
        exit_json: "",
        report_json: "",
        evidence: to.is_ended().then_some(&ev),
        obs: Observation::Executor,
    })
    .await
}

async fn rev(j: &Journal, sid: &str) -> i64 {
    j.get_agent_session(sid)
        .await
        .unwrap()
        .unwrap()
        .registry_rev
}

/// Everything a write could change, for "nothing changed" assertions.
async fn dump(j: &Journal, sid: &str) -> String {
    format!(
        "{:?} {:?} {:?}",
        j.get_agent_session(sid).await.unwrap(),
        j.list_attempts(sid).await.unwrap(),
        j.active_claim(sid).await.unwrap()
    )
}

/// The invariants R2B promises for every session at every commit.
async fn assert_consistent(j: &Journal, sid: &str) {
    let s = j.get_agent_session(sid).await.unwrap().expect("session");
    let attempts = j.list_attempts(sid).await.unwrap();
    let claim = j.active_claim(sid).await.unwrap();
    let ctx = format!("{sid}: {s:?} {claim:?} {attempts:?}");
    let numbers: Vec<i64> = attempts.iter().map(|a| a.attempt_no).collect();
    assert_eq!(
        numbers,
        (1..=attempts.len() as i64).collect::<Vec<_>>(),
        "{ctx}"
    );
    let last = attempts.last().expect("attempt");
    let unresolved: Vec<_> = attempts
        .iter()
        .filter(|a| a.attempt_phase().is_unresolved())
        .collect();
    assert!(unresolved.len() <= 1, "{ctx}");
    assert_eq!(
        claim.map(|c| c.attempt_id),
        unresolved.first().map(|a| a.attempt_id.clone()),
        "the claim is held by the unresolved attempt, or by nobody: {ctx}"
    );
    let want = ExecutionState::for_phase(last.attempt_phase());
    let fresh = s.status == "created" && last.phase == "REQUESTED";
    assert!(s.execution_state() == want || fresh, "{ctx}");
    for a in &attempts {
        assert_eq!(a.ended_ms > 0, a.attempt_phase().is_ended(), "{ctx}");
    }
}

// ------------------------------------------------------------------------------------------- F2

/// T04: once an attempt is bound to an Executor instance, another instance cannot change it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t04_reports_of_another_executor_instance_are_refused() {
    let (_db, j) = setup().await;
    let sid = register(&j, 1).await;
    let aid = ack(&j, &sid, 1, X2).await;
    report(&j, &sid, 1, X2, AttemptPhase::Running, 5, None)
        .await
        .expect("the bound instance reports");
    let before = dump(&j, &sid).await;
    for to in ATTEMPT_PHASES {
        let e = report(&j, &sid, 1, X1, to, 99, None)
            .await
            .expect_err("old instance");
        assert!(matches!(e, RegistryError::StaleReport(_)), "{to}: {e:?}");
    }
    // an answer without identity is unknown, not trusted
    let e = report(&j, &sid, 1, "", AttemptPhase::Completed, 99, None)
        .await
        .expect_err("anonymous");
    assert!(matches!(e, RegistryError::StaleReport(_)), "{e:?}");
    // neither is a late acknowledgement naming another process
    for (esid, instance) in [("exec-other", X2), (&*format!("exec-{sid}-1"), X1)] {
        let e = j
            .attempt_mark_dispatched(&aid, esid, 9, 9, instance)
            .await
            .expect_err("rebinding");
        assert!(matches!(e, RegistryError::StaleReport(_)), "{e:?}");
    }
    assert_eq!(dump(&j, &sid).await, before, "nothing changed");
    // the bound instance can still finish it
    report(&j, &sid, 1, X2, AttemptPhase::Completed, 6, None)
        .await
        .expect("bound instance ends it");
    assert_consistent(&j, &sid).await;
}

/// A successor instance only has its predecessor's ledger record: it may say "cannot tell" or
/// "still there", never how the process ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_successor_instance_can_only_report_unknown_or_reconciled_running() {
    let (_db, j) = setup().await;
    let sid = register(&j, 2).await;
    let aid = ack(&j, &sid, 1, X1).await;
    let esid = format!("exec-{sid}-1");
    for (to, ok) in [
        (AttemptPhase::Running, false),
        (AttemptPhase::Completed, false),
        (AttemptPhase::Failed, false),
        (AttemptPhase::ReconciledRunning, true),
        (AttemptPhase::Unknown, true),
    ] {
        let r = j
            .apply_report(&AttemptReport {
                attempt_id: &aid,
                to,
                reporter: Some(Reporter {
                    executor_session_id: &esid,
                    instance_id: X2,
                    spawn_instance_id: X1,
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
            })
            .await;
        assert_eq!(r.is_ok(), ok, "{to}: {r:?}");
    }
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(a.executor_instance_id, X1, "the binding never moves");
    assert_consistent(&j, &sid).await;
}

/// An attempt without instance id (E03 / R2A row) stays unknown and keeps working as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_attempt_without_instance_id_stays_unknown_and_usable() {
    let (_db, j) = setup().await;
    let sid = register(&j, 3).await;
    let aid = ack(&j, &sid, 1, "").await;
    // a repeated acknowledgement does not invent the missing identity
    j.attempt_mark_dispatched(&aid, &format!("exec-{sid}-1"), 1, 1, X1)
        .await
        .expect("repeat");
    report(&j, &sid, 1, X1, AttemptPhase::Running, 1, None)
        .await
        .expect("running");
    let a = j.get_attempt(&aid).await.unwrap().unwrap();
    assert_eq!(a.executor_instance_id, "");
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 2, None)
        .await
        .expect("completed");
    assert_consistent(&j, &sid).await;
}

// ------------------------------------------------------------------------------------------- F3

/// T05: the watcher of attempt 1 reports (every phase) after attempt 2 is running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t05_late_watcher_of_an_old_attempt_cannot_touch_the_new_one() {
    let (_db, j) = setup().await;
    let sid = register(&j, 10).await;
    let a1 = ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 3, None)
        .await
        .unwrap();
    assert_eq!(
        try_open(&j, &sid, 2, "req-t05").await.unwrap(),
        OpenOutcome::Opened
    );
    ack(&j, &sid, 2, X1).await;
    report(&j, &sid, 2, X1, AttemptPhase::Running, 1, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    for to in ATTEMPT_PHASES {
        let r = report(&j, &sid, 1, X1, to, 99, None).await;
        // the exact replay of what ended attempt 1 is a no-op; everything else is refused
        assert_eq!(r.is_ok(), to == AttemptPhase::Completed, "{to}: {r:?}");
    }
    for to in [
        ExecutionState::Completed,
        ExecutionState::Failed,
        ExecutionState::Unknown,
        ExecutionState::Running,
    ] {
        j.update_agent_session(&sid, &a1, None, to, "ses_x", "m", 99, Observation::Executor)
            .await
            .expect_err("session write for an old attempt");
    }
    let e = j
        .record_observation(&sid, &a1, None, Observation::ExecutorUnreachable)
        .await
        .expect_err("connection write for an old attempt");
    assert!(matches!(e, RegistryError::StaleReport(_)), "{e:?}");
    j.set_attempt_evidence(&a1, "{\"late\":true}")
        .await
        .unwrap();
    assert_eq!(dump(&j, &sid).await, before, "attempt 1 changed nothing");
    assert_consistent(&j, &sid).await;
}

/// T05 on legacy data: an older attempt that is still unresolved may be settled by its own
/// reports, but the session keeps speaking for the attempt that holds the claim.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_unresolved_older_attempt_does_not_drive_the_session() {
    let (db, j) = setup().await;
    let sid = register(&j, 11).await;
    let a1 = ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 3, None)
        .await
        .unwrap();
    assert_eq!(
        try_open(&j, &sid, 2, "req-legacy").await.unwrap(),
        OpenOutcome::Opened
    );
    let a2 = ack(&j, &sid, 2, X1).await;
    report(&j, &sid, 2, X1, AttemptPhase::Running, 1, None)
        .await
        .unwrap();
    // Such a pair can only come from data written before R2A.
    sql(
        &db,
        &format!(
            "UPDATE execution_attempt SET phase='EXECUTING', ended_ms=0 WHERE attempt_id='{a1}';"
        ),
    )
    .await;
    for to in [AttemptPhase::Unknown, AttemptPhase::Failed] {
        report(&j, &sid, 1, X1, to, 4, None).await.unwrap();
        let s = j.get_agent_session(&sid).await.unwrap().unwrap();
        assert_eq!(s.execution_state(), ExecutionState::Running, "{to}: {s:?}");
        let claim = j.active_claim(&sid).await.unwrap().expect("claim");
        assert_eq!(claim.attempt_id, a2);
    }
    assert_consistent(&j, &sid).await;
}

/// T06, T07, T08: no way back to STARTING / EXECUTING without opening an attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t06_t07_t08_no_regression_without_a_new_attempt() {
    let (_db, j) = setup().await;
    let sid = register(&j, 20).await;
    let aid = ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Running, 1, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    let starting = |j: Arc<Journal>, sid: String, aid: String| async move {
        j.update_agent_session(
            &sid,
            &aid,
            None,
            ExecutionState::Starting,
            "",
            "",
            0,
            Observation::Executor,
        )
        .await
    };
    // T07
    let e = starting(j.clone(), sid.clone(), aid.clone())
        .await
        .unwrap_err();
    assert!(
        matches!(e, RegistryError::InvalidTransition { .. }),
        "{e:?}"
    );
    // T08: late EXECUTING report, and the late acknowledgement that used to cause it
    let e = report(&j, &sid, 1, X1, AttemptPhase::Executing, 1, None)
        .await
        .unwrap_err();
    assert!(
        matches!(e, RegistryError::InvalidTransition { .. }),
        "{e:?}"
    );
    ack(&j, &sid, 1, X1).await;
    assert_eq!(dump(&j, &sid).await, before);
    // ... also not through UNKNOWN once a process is known
    report(&j, &sid, 1, X1, AttemptPhase::Unknown, 1, None)
        .await
        .unwrap();
    let e = report(&j, &sid, 1, X1, AttemptPhase::Executing, 1, None)
        .await
        .unwrap_err();
    assert!(
        matches!(e, RegistryError::InvalidTransition { .. }),
        "{e:?}"
    );
    // T06
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 2, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    let e = starting(j.clone(), sid.clone(), aid).await.unwrap_err();
    assert!(
        matches!(e, RegistryError::InvalidTransition { .. }),
        "{e:?}"
    );
    assert_eq!(dump(&j, &sid).await, before);
    // the legitimate way
    assert_eq!(
        try_open(&j, &sid, 2, "req-t06").await.unwrap(),
        OpenOutcome::Opened
    );
    assert_eq!(
        j.get_agent_session(&sid).await.unwrap().unwrap().status,
        "starting"
    );
    assert_consistent(&j, &sid).await;
}

// ------------------------------------------------------------------------------- F10: revision

/// T09: N writers holding the same revision — exactly one lands, the others are told.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t09_writers_with_the_same_revision_cannot_lose_an_update() {
    let (_db, j) = setup().await;
    for round in 0..5 {
        let sid = register(&j, 30 + round).await;
        ack(&j, &sid, 1, X1).await;
        let basis = rev(&j, &sid).await;
        let tasks: Vec<_> = (1..=8)
            .map(|seq| {
                let (j, sid) = (j.clone(), sid.clone());
                tokio::spawn(async move {
                    let to = AttemptPhase::Running;
                    (seq, report(&j, &sid, 1, X1, to, seq, Some(basis)).await)
                })
            })
            .collect();
        let mut won = Vec::new();
        for t in tasks {
            let (seq, r) = t.await.unwrap();
            match r {
                Ok(()) => won.push(seq),
                Err(RegistryError::Conflict(_)) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        assert_eq!(won.len(), 1, "round {round}: exactly one writer wins");
        assert_eq!(rev(&j, &sid).await, basis + 1);
        let a = &j.list_attempts(&sid).await.unwrap()[0];
        assert_eq!(a.last_seq, won[0], "the winner's data is what is stored");
        assert_consistent(&j, &sid).await;
    }
}

/// T09b: without a caller revision every concurrent write is applied, none lost (revision counts).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t09_unconditional_writers_are_serialised_not_lost() {
    let (_db, j) = setup().await;
    let sid = register(&j, 39).await;
    ack(&j, &sid, 1, X1).await;
    let basis = rev(&j, &sid).await;
    let tasks: Vec<_> = (1..=6)
        .map(|seq| {
            let (j, sid) = (j.clone(), sid.clone());
            tokio::spawn(
                async move { report(&j, &sid, 1, X1, AttemptPhase::Running, seq, None).await },
            )
        })
        .collect();
    for t in tasks {
        t.await.unwrap().expect("applied after retry");
    }
    assert_eq!(rev(&j, &sid).await, basis + 6);
    assert_eq!(j.list_attempts(&sid).await.unwrap()[0].last_seq, 6);
}

/// T10: a stale write is refused even when the state VALUE it carries is the current one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t10_stale_write_with_the_same_state_value_is_refused() {
    let (_db, j) = setup().await;
    let sid = register(&j, 40).await;
    let aid = ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Running, 1, None)
        .await
        .unwrap();
    let stale = rev(&j, &sid).await;
    j.record_observation(&sid, &aid, Some(stale), Observation::ExecutorUnreachable)
        .await
        .expect("current revision");
    let before = dump(&j, &sid).await;
    let running = ExecutionState::Running;
    for r in [
        report(&j, &sid, 1, X1, AttemptPhase::Running, 1, Some(stale)).await,
        j.update_agent_session(
            &sid,
            &aid,
            Some(stale),
            running,
            "",
            "",
            0,
            Observation::Executor,
        )
        .await,
        j.record_observation(&sid, &aid, Some(stale), Observation::Executor)
            .await,
    ] {
        assert!(matches!(r, Err(RegistryError::Conflict(_))), "{r:?}");
    }
    assert_eq!(dump(&j, &sid).await, before, "newer data kept");
    j.update_agent_session(
        &sid,
        &aid,
        Some(stale + 1),
        running,
        "",
        "",
        0,
        Observation::Executor,
    )
    .await
    .expect("fresh revision, same state");
}

// ---------------------------------------------------------------------------- F10: references

/// T11: no attempt and no claim for a session that does not exist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t11_open_attempt_for_a_missing_session_is_refused() {
    let (_db, j) = setup().await;
    let e = try_open(&j, "ses-ghost", 1, "req-ghost").await.unwrap_err();
    assert!(matches!(e, RegistryError::NotFound(_)), "{e:?}");
    assert!(j.active_claim("ses-ghost").await.unwrap().is_none());
    assert!(j.list_attempts("ses-ghost").await.unwrap().is_empty());
    assert!(j.list_open_attempts().await.unwrap().is_empty());
}

/// T12: only the next number is accepted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t12_inconsistent_attempt_numbers_are_refused() {
    let (_db, j) = setup().await;
    let sid = register(&j, 50).await;
    ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 1, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    for no in [-1, 0, 1, 3, 7] {
        assert_eq!(
            try_open(&j, &sid, no, &format!("req-t12-{no}"))
                .await
                .unwrap(),
            OpenOutcome::NumberMismatch { expected: 2 }
        );
    }
    assert_eq!(dump(&j, &sid).await, before);
    assert_eq!(
        try_open(&j, &sid, 2, "req-t12").await.unwrap(),
        OpenOutcome::Opened
    );
    assert_consistent(&j, &sid).await;
}

// ----------------------------------------------------------------------- F4: fault injection

/// T13: a failure at any statement of `open_attempt` (session, claim, attempt) leaves nothing.
/// The same for registration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t13_fault_while_opening_leaves_no_partial_state() {
    let (db, j) = setup().await;
    let sid = register(&j, 60).await;
    ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 1, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    for (what, table) in [
        ("session", "agent_session"),
        ("claim", "session_active_attempt"),
        ("attempt", "execution_attempt"),
    ] {
        sql(
            &db,
            &format!("DEFINE EVENT boom ON {table} WHEN true THEN {{ THROW 'injected' }};"),
        )
        .await;
        let e = try_open(&j, &sid, 2, "req-t13").await.unwrap_err();
        assert!(matches!(e, RegistryError::Db(_)), "{what}: {e:?}");
        assert_eq!(dump(&j, &sid).await, before, "{what}: partial state");
        let reg = j
            .register_session(&NewSession {
                sid: "ses-boom",
                owner: "owner",
                client_request_id: "req-boom",
                workspace_id: "ws-1",
                workspace_name: "proj",
                title: "t",
                prompt: "p",
                attempt_id: "ses-boom-a1",
                command_id: "hq-boom",
                work_context_json: "",
                scope: None,
                acceptance: None,
                profile_principal: "owner",
                profile_revision: 1,
            })
            .await;
        assert!(reg.is_err(), "{what}");
        assert!(
            j.get_agent_session("ses-boom").await.unwrap().is_none(),
            "{what}"
        );
        assert!(
            j.get_attempt("ses-boom-a1").await.unwrap().is_none(),
            "{what}"
        );
        assert!(
            j.active_claim("ses-boom").await.unwrap().is_none(),
            "{what}"
        );
        sql(&db, &format!("REMOVE EVENT boom ON {table};")).await;
    }
    assert_eq!(
        try_open(&j, &sid, 2, "req-t13").await.unwrap(),
        OpenOutcome::Opened
    );
    assert_consistent(&j, &sid).await;
}

/// T14: a failure at any statement of a terminal update, or of the dispatch acknowledgement,
/// leaves session, attempt and claim exactly as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t14_fault_in_terminal_update_or_ack_keeps_everything_consistent() {
    let (db, j) = setup().await;
    let sid = register(&j, 70).await;
    let boom = |t: &str| format!("DEFINE EVENT boom ON {t} WHEN true THEN {{ THROW 'injected' }};");
    let before = dump(&j, &sid).await;
    for table in ["agent_session", "execution_attempt"] {
        sql(&db, &boom(table)).await;
        let e = j
            .attempt_mark_dispatched(&format!("{sid}-a1"), "exec-x", 1, 1, X1)
            .await
            .unwrap_err();
        assert!(matches!(e, RegistryError::Db(_)), "{table}: {e:?}");
        assert_eq!(dump(&j, &sid).await, before, "ack / {table}");
        sql(&db, &format!("REMOVE EVENT boom ON {table};")).await;
    }
    ack(&j, &sid, 1, X1).await;
    report(&j, &sid, 1, X1, AttemptPhase::Running, 1, None)
        .await
        .unwrap();
    let before = dump(&j, &sid).await;
    for table in [
        "agent_session",
        "execution_attempt",
        "session_active_attempt",
    ] {
        sql(&db, &boom(table)).await;
        for to in [
            AttemptPhase::Completed,
            AttemptPhase::Failed,
            AttemptPhase::Cancelled,
        ] {
            let e = report(&j, &sid, 1, X1, to, 2, None).await.unwrap_err();
            assert!(matches!(e, RegistryError::Db(_)), "{table} {to}: {e:?}");
            assert_eq!(dump(&j, &sid).await, before, "{to} / {table}");
        }
        sql(&db, &format!("REMOVE EVENT boom ON {table};")).await;
        assert_consistent(&j, &sid).await;
    }
    report(&j, &sid, 1, X1, AttemptPhase::Completed, 2, None)
        .await
        .expect("works once the fault is gone");
    assert_consistent(&j, &sid).await;
}

// ------------------------------------------------------------------------------------ races

/// T16 (registry): cancellation, natural end and observations race; one outcome, all rows agree.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t16_racing_cancel_and_terminal_reports_agree() {
    let (_db, j) = setup().await;
    for round in 0..8 {
        let sid = register(&j, 80 + round).await;
        ack(&j, &sid, 1, X1).await;
        let tasks: Vec<_> = [
            AttemptPhase::Completed,
            AttemptPhase::Cancelled,
            AttemptPhase::CancelUnverified,
            AttemptPhase::Running,
            AttemptPhase::Unknown,
            AttemptPhase::Failed,
        ]
        .into_iter()
        .map(|to| {
            let (j, sid) = (j.clone(), sid.clone());
            tokio::spawn(async move { (to, report(&j, &sid, 1, X1, to, 1, None).await) })
        })
        .collect();
        let mut ended = Vec::new();
        for t in tasks {
            let (to, r) = t.await.unwrap();
            if r.is_ok() && to.is_ended() {
                ended.push(to);
            }
        }
        assert_consistent(&j, &sid).await;
        let a = &j.list_attempts(&sid).await.unwrap()[0];
        assert_eq!(
            ended.len(),
            1,
            "round {round}: exactly one end was accepted"
        );
        assert_eq!(a.phase, ended[0].as_str());
    }
}

/// T17 (registry): follow-ups hammer the session while the first attempt ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t17_followups_racing_the_terminal_update_keep_the_claim_intact() {
    let (_db, j) = setup().await;
    for round in 0..6 {
        let sid = register(&j, 90 + round).await;
        ack(&j, &sid, 1, X1).await;
        let end = {
            let (j, sid) = (j.clone(), sid.clone());
            tokio::spawn(
                async move { report(&j, &sid, 1, X1, AttemptPhase::Completed, 1, None).await },
            )
        };
        let opens: Vec<_> = (0..6)
            .map(|i| {
                let (j, sid) = (j.clone(), sid.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(4 * i)).await;
                    try_open(&j, &sid, 2, &format!("req-t17-{i}")).await
                })
            })
            .collect();
        let mut opened = 0;
        for t in opens {
            match t.await.unwrap().expect("open") {
                OpenOutcome::Opened => opened += 1,
                OpenOutcome::ActiveAttempt => {}
                other => panic!("{other:?}"),
            }
        }
        end.await.unwrap().expect("terminal update");
        assert!(opened <= 1);
        assert_consistent(&j, &sid).await;
        if opened == 1 {
            let claim = j.active_claim(&sid).await.unwrap().expect("claim");
            assert_eq!(claim.attempt_id, format!("{sid}-a2"));
        }
    }
}

// -------------------------------------------------------------------------------- migration

/// v6 repairs sessions left behind by the old two-step writes, once, and invents no identity.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_migration_v6_resyncs_partial_updates_and_is_idempotent() {
    let (db, j) = setup().await;
    // (a) crash between "attempt COMPLETED" and the session write
    let a = register(&j, 200).await;
    ack(&j, &a, 1, "").await;
    report(&j, &a, 1, "", AttemptPhase::Completed, 1, None)
        .await
        .unwrap();
    // (b) crash between opening attempt 2 and the session write
    let b = register(&j, 201).await;
    ack(&j, &b, 1, "").await;
    report(&j, &b, 1, "", AttemptPhase::Completed, 1, None)
        .await
        .unwrap();
    try_open(&j, &b, 2, "req-mig").await.unwrap();
    // (c) untouched: registered, not dispatched
    let c = register(&j, 202).await;
    sql(
        &db,
        &format!(
            "UPDATE agent_session SET status='running' WHERE sid='{a}'; \
             UPDATE agent_session SET status='completed' WHERE sid='{b}'; \
             REMOVE FIELD executor_instance_id ON execution_attempt; \
             DELETE schema_version WHERE version = 6;"
        ),
    )
    .await;
    let c_before = dump(&j, &c).await;
    j.migrate().await.expect("migrate");
    for (sid, status) in [(&a, "completed"), (&b, "starting"), (&c, "created")] {
        let s = j.get_agent_session(sid).await.unwrap().unwrap();
        assert_eq!(s.status, status, "{sid}");
        assert_consistent(&j, sid).await;
        for x in j.list_attempts(sid).await.unwrap() {
            assert_eq!(x.executor_instance_id, "");
        }
    }
    assert_eq!(dump(&j, &c).await, c_before);
    let snap = (dump(&j, &a).await, dump(&j, &b).await);
    j.migrate().await.expect("again");
    assert_eq!((dump(&j, &a).await, dump(&j, &b).await), snap, "idempotent");
    let d = j.list_diagnostics(&a).await.unwrap();
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "session_state_resynced");
}
