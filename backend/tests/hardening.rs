//! E04.01 R2C: request identity (F6), database fault classification (F5) and historical data (F7)
//! at registry level, against a real SurrealDB. The HTTP side is in `tests/sessions.rs` (`r2c_*`).

mod support;

use agent_hq_backend::journal::Journal;
use agent_hq_backend::session_state::{
    AttemptPhase, EvidenceSource, ExecutionState, RegistryError, TerminalEvidence,
};
use agent_hq_backend::session_store::{NewAttempt, NewSession, OpenOutcome, RegisterOutcome};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::Db;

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

#[derive(Clone, Copy, Debug, PartialEq)]
struct Req {
    owner: &'static str,
    ws: &'static str,
    prompt: &'static str,
    scope: Option<&'static str>,
    acceptance: Option<&'static str>,
}

const BASE: Req = Req {
    owner: "owner",
    ws: "ws-1",
    prompt: "do it",
    scope: Some("src/"),
    acceptance: Some("tests pass"),
};

/// The same request id with one semantic field changed (T02-T05).
fn variants() -> Vec<Req> {
    vec![
        Req { ws: "ws-2", ..BASE },
        Req {
            prompt: "do it!",
            ..BASE
        },
        Req {
            scope: Some("docs/"),
            ..BASE
        },
        Req {
            scope: None,
            ..BASE
        },
        Req {
            acceptance: Some("reviewed"),
            ..BASE
        },
        Req {
            acceptance: None,
            ..BASE
        },
    ]
}

async fn register(
    j: &Journal,
    sid: &str,
    crid: &str,
    r: Req,
) -> Result<RegisterOutcome, RegistryError> {
    let ctx = serde_json::json!({"scope": r.scope, "acceptance": r.acceptance}).to_string();
    j.register_session(&NewSession {
        sid,
        owner: r.owner,
        client_request_id: crid,
        workspace_id: r.ws,
        workspace_name: "proj",
        title: "t",
        prompt: r.prompt,
        attempt_id: &format!("{sid}-a1"),
        command_id: &format!("hq-{sid}-a1"),
        work_context_json: &ctx,
        scope: r.scope,
        acceptance: r.acceptance,
        profile_principal: r.owner,
        profile_revision: 1,
    })
    .await
}

async fn open(j: &Journal, sid: &str, no: i64, crid: &str) -> Result<OpenOutcome, RegistryError> {
    j.open_attempt(&NewAttempt {
        attempt_id: &format!("{sid}-a{no}"),
        sid,
        attempt_no: no,
        command_id: &format!("hq-{sid}-a{no}"),
        client_request_id: crid,
        prompt: "next",
        native_session_id: "ses_n",
    })
    .await
}

async fn complete(j: &Journal, sid: &str, no: i64) -> Result<(), RegistryError> {
    let ev = TerminalEvidence {
        source: EvidenceSource::ExecutorExit,
        command_id: format!("hq-{sid}-a{no}"),
        executor_session_id: format!("exec-{sid}-{no}"),
        executor_instance_id: "exi-1".into(),
        reason: "test".into(),
        exit: Some(serde_json::json!({"success": true, "code": 0})),
        report: Some(serde_json::json!({"status":"VerifiedCleanWithinSession",
            "direct_child_reaped":true,"session_empty":true,"io_end_observed":true,
            "io_workers_joined":true,"subtree_verified":true,"unattributed":[],"escaped":[],"zombies":[]})),
    };
    j.attempt_update(
        &format!("{sid}-a{no}"),
        AttemptPhase::Completed,
        "",
        0,
        "",
        false,
        "",
        "",
        Some(&ev),
    )
    .await
}

// ------------------------------------------------------------------------------------------- F6

/// T01-T05: the same id returns the session only for the same payload; nothing is ever added.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t01_t05_a_request_id_stands_for_one_payload() {
    let (mut db, j) = setup().await;
    let first = register(&j, "ses-a", "req-same-0001", BASE).await.unwrap();
    assert!(matches!(first, RegisterOutcome::Created));
    // T08: the answers are the same after the database was killed and migrated again.
    for round in 0..2 {
        let again = register(&j, &format!("ses-b{round}"), "req-same-0001", BASE).await;
        match again.unwrap() {
            RegisterOutcome::Replayed(s) => assert_eq!(s.sid, "ses-a"),
            other => panic!("{other:?}"),
        }
        for v in variants() {
            let r = register(&j, &format!("ses-c{round}"), "req-same-0001", v).await;
            assert!(
                matches!(r, Ok(RegisterOutcome::RequestIdReused)),
                "{v:?}: {r:?}"
            );
        }
        assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 1);
        assert_eq!(j.list_open_attempts().await.unwrap().len(), 1);
        if round == 0 {
            restart(&mut db).await;
            db.journal().await.migrate().await.expect("migrate again");
        }
    }
}

/// The whole text counts, also beyond the part kept for display: only the stored digest can tell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_long_task_texts_are_compared_in_full() {
    let (_db, j) = setup().await;
    let long: &'static str = Box::leak("s".repeat(2500).into_boxed_str());
    let tail: &'static str = Box::leak(format!("{}!", "s".repeat(2499)).into_boxed_str());
    let request = |scope| Req {
        scope: Some(scope),
        ..BASE
    };
    let first = register(&j, "ses-a", "req-long-0001", request(long)).await;
    assert!(matches!(first, Ok(RegisterOutcome::Created)));
    let same = register(&j, "ses-b", "req-long-0001", request(long)).await;
    assert!(
        matches!(&same, Ok(RegisterOutcome::Replayed(s)) if s.sid == "ses-a"),
        "{same:?}"
    );
    let other = register(&j, "ses-c", "req-long-0001", request(tail)).await;
    assert!(
        matches!(other, Ok(RegisterOutcome::RequestIdReused)),
        "{other:?}"
    );
}

/// T06: request ids belong to their owner. Another owner's identical id is simply unused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t06_request_ids_of_other_owners_are_invisible() {
    let (_db, j) = setup().await;
    register(&j, "ses-a", "req-same-0001", BASE).await.unwrap();
    let other = Req {
        owner: "mallory",
        ..BASE
    };
    let seen = j
        .earlier_registration(
            "mallory",
            "req-same-0001",
            &agent_hq_backend::request_identity::RequestPayload {
                workspace_id: "ws-1",
                prompt: "do it",
                scope: Some("src/"),
                acceptance: Some("tests pass"),
            },
        )
        .await
        .unwrap();
    assert!(seen.is_none(), "{seen:?}");
    let r = register(&j, "ses-m", "req-same-0001", other).await.unwrap();
    assert!(matches!(r, RegisterOutcome::Created), "{r:?}");
    for (owner, sid) in [("owner", "ses-a"), ("mallory", "ses-m")] {
        let list = j.list_agent_sessions(owner).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].sid, sid);
    }
}

/// T07: eight concurrent requests with one id and different payloads. One registers; whoever sent
/// the same payload gets that session, everybody else is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2c_t07_concurrent_requests_with_one_id_never_mix() {
    let (_db, j) = setup().await;
    let mut payloads = vec![BASE, BASE];
    payloads.extend(variants());
    assert_eq!(payloads.len(), 8);
    for round in 0..8 {
        let crid = format!("req-race-{round:04}");
        let tasks: Vec<_> = payloads
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (j, crid, p) = (j.clone(), crid.clone(), *p);
                tokio::spawn(async move {
                    let sid = format!("ses-r{round}-{i}");
                    (sid.clone(), p, register(&j, &sid, &crid, p).await)
                })
            })
            .collect();
        let mut done = Vec::new();
        for t in tasks {
            done.push(t.await.unwrap());
        }
        let won: Vec<_> = done
            .iter()
            .filter(|(_, _, r)| matches!(r, Ok(RegisterOutcome::Created)))
            .collect();
        assert_eq!(won.len(), 1, "round {round}: {done:?}");
        let (winner, payload) = (&won[0].0, won[0].1);
        for (sid, p, r) in &done {
            match r {
                Ok(RegisterOutcome::Created) => assert_eq!(sid, winner),
                Ok(RegisterOutcome::Replayed(s)) => {
                    assert_eq!((&s.sid, *p), (winner, payload), "wrong association");
                }
                Ok(RegisterOutcome::RequestIdReused) => assert_ne!(*p, payload, "{sid}"),
                other => panic!("round {round}: {other:?}"),
            }
        }
        let s = j.get_agent_session(winner).await.unwrap().unwrap();
        assert_eq!(s.workspace_id, payload.ws);
        assert_eq!(
            j.list_attempts(winner).await.unwrap()[0].prompt,
            payload.prompt
        );
    }
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 8);
}

/// Payloads recorded before v7: comparable when everything was kept, otherwise refused with the
/// session named, never guessed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_older_registrations_are_compared_conservatively() {
    let (db, j) = setup().await;
    register(&j, "ses-a", "req-kept-0001", BASE).await.unwrap();
    register(&j, "ses-b", "req-lost-0001", BASE).await.unwrap();
    sql(
        &db,
        "UPDATE agent_session SET request_digest = NONE; \
         UPDATE agent_session SET work_context_json = NONE WHERE sid = 'ses-b';",
    )
    .await;
    let r = register(&j, "ses-x", "req-kept-0001", BASE).await.unwrap();
    assert!(
        matches!(&r, RegisterOutcome::Replayed(s) if s.sid == "ses-a"),
        "{r:?}"
    );
    for v in variants() {
        let r = register(&j, "ses-x", "req-kept-0001", v).await.unwrap();
        assert!(matches!(r, RegisterOutcome::RequestIdReused), "{v:?} {r:?}");
    }
    let r = register(&j, "ses-x", "req-lost-0001", BASE).await.unwrap();
    assert!(
        matches!(&r, RegisterOutcome::NotComparable { sid, .. } if sid == "ses-b"),
        "{r:?}"
    );
    let r = register(&j, "ses-x", "req-lost-0001", Req { ws: "ws-2", ..BASE })
        .await
        .unwrap();
    assert!(matches!(r, RegisterOutcome::RequestIdReused), "{r:?}");
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 2);
}

// ------------------------------------------------------------------------------------------- F5

/// T09: one certain collision. The registry transaction takes 300 ms and another writer commits
/// the same row in the middle of it: the first round must fail and a second one must succeed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t09_a_lost_race_is_repeated_and_succeeds() {
    let (db, j) = setup().await;
    register(&j, "ses-l", "req-lost-0002", BASE).await.unwrap();
    sql(
        &db,
        "DEFINE EVENT slow ON agent_session WHEN $before.registry_rev != $after.registry_rev \
         THEN { sleep(300ms) };",
    )
    .await;
    let other = db.raw().await;
    let t0 = Instant::now();
    let (write, ()) = tokio::join!(
        j.attempt_mark_dispatched("ses-l-a1", "exec-1", 1, 1, "exi-1"),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            other
                .query("UPDATE agent_session SET title = 'x' WHERE sid = 'ses-l';")
                .await
                .unwrap()
                .check()
                .expect("the other writer commits first");
        }
    );
    write.expect("absorbed");
    let took = t0.elapsed();
    assert!(
        took >= Duration::from_millis(600),
        "one round only: {took:?}"
    );
    let s = j.get_agent_session("ses-l").await.unwrap().unwrap();
    assert_eq!(
        (s.registry_rev, s.title.as_str()),
        (2, "x"),
        "both writes kept"
    );
}

/// T09: somebody else keeps writing the same rows. Every registry write gets through; none of them
/// reports a database error.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2c_t09_foreign_write_conflicts_are_absorbed() {
    let (db, j) = setup().await;
    register(&j, "ses-h", "req-hammer-01", BASE).await.unwrap();
    // Registry transactions stay open for a while; the other writer commits in the middle of them.
    sql(
        &db,
        "DEFINE EVENT slow ON agent_session WHEN $before.registry_rev != $after.registry_rev THEN { sleep(8ms) };",
    )
    .await;
    let stop = Arc::new(AtomicBool::new(false));
    let hammer = {
        let (c, stop) = (db.raw().await, stop.clone());
        tokio::spawn(async move {
            let mut wrote = 0u32;
            while !stop.load(Ordering::SeqCst) {
                let r = c
                    .query(
                        "BEGIN; UPDATE agent_session SET title = 'x' WHERE sid='ses-h'; \
                         UPDATE execution_attempt SET exit_json = '{}' WHERE sid='ses-h'; COMMIT;",
                    )
                    .await;
                wrote += u32::from(r.is_ok_and(|r| r.check().is_ok()));
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            wrote
        })
    };
    for no in 1..=12 {
        let aid = format!("ses-h-a{no}");
        if no > 1 {
            let opened = open(&j, "ses-h", no, &format!("req-hammer-a{no}")).await;
            assert_eq!(opened, Ok(OpenOutcome::Opened));
        }
        j.attempt_mark_dispatched(&aid, &format!("exec-ses-h-{no}"), 1, 1, "exi-1")
            .await
            .expect("ack");
        j.set_attempt_evidence(&aid, "{\"kept\":true}")
            .await
            .expect("evidence");
        complete(&j, "ses-h", no).await.expect("complete");
    }
    stop.store(true, Ordering::SeqCst);
    let wrote = hammer.await.unwrap();
    assert!(
        wrote > 36,
        "fewer foreign writes than registry writes: {wrote}"
    );
    let attempts = j.list_attempts("ses-h").await.unwrap();
    assert_eq!(attempts.len(), 12);
    assert!(attempts
        .iter()
        .all(|a| a.phase == "COMPLETED" && a.evidence_json.contains("kept")));
}

/// T10: a database that does not answer is "unavailable", quickly and without retries, not a
/// conflict. When it is back the interrupted write is either complete or absent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t10_unanswered_database_is_unavailable_not_a_conflict() {
    let (mut db, j) = setup().await;
    register(&j, "ses-a", "req-down-0001", BASE).await.unwrap();
    let pid = db.child.as_ref().unwrap().id().unwrap() as i32;
    // Frozen: the connection stays open, nothing answers.
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    let t0 = Instant::now();
    let answers = tokio::time::timeout(Duration::from_secs(40), async {
        tokio::join!(
            j.attempt_mark_dispatched("ses-a-a1", "exec-1", 1, 1, "exi-1"),
            register(&j, "ses-n", "req-down-0002", BASE),
        )
    })
    .await;
    let took = t0.elapsed();
    unsafe { libc::kill(pid, libc::SIGCONT) };
    let (write, read) = answers.expect("the calls must not hang");
    assert!(matches!(write, Err(RegistryError::Unavailable(_))));
    assert!(matches!(read, Err(RegistryError::Unavailable(_))));
    assert!(took < Duration::from_secs(20), "{took:?}");
    // Repeating both is safe and ends in exactly one session and one binding.
    j.attempt_mark_dispatched("ses-a-a1", "exec-1", 1, 1, "exi-1")
        .await
        .expect("ack again");
    register(&j, "ses-n", "req-down-0002", BASE)
        .await
        .expect("register again");
    // Gone: the process is dead.
    let mut child = db.child.take().unwrap();
    child.kill().await.unwrap();
    let gone = open(&j, "ses-a", 2, "req-down-0003").await;
    assert!(
        matches!(gone, Err(RegistryError::Unavailable(_))),
        "{gone:?}"
    );
    db.spawn().await;
    let j = db.journal().await;
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 2);
    assert_eq!(j.list_attempts("ses-a").await.unwrap().len(), 1);
}

/// A write the schema refuses is a constraint violation, whatever statement of the transaction.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_constraint_violations_are_reported_as_such() {
    let (_db, j) = setup().await;
    register(&j, "ses-a", "req-cons-0001", BASE).await.unwrap();
    // attempt id taken by the first session: unique index
    let r = j
        .register_session(&NewSession {
            sid: "ses-b",
            owner: "owner",
            client_request_id: "req-cons-0002",
            workspace_id: "ws-1",
            workspace_name: "proj",
            title: "t",
            prompt: "p",
            attempt_id: "ses-a-a1",
            command_id: "hq-x",
            work_context_json: "",
            scope: None,
            acceptance: None,
            profile_principal: "owner",
            profile_revision: 1,
        })
        .await;
    match r {
        Err(RegistryError::Constraint(m)) => assert!(m.contains("ses-a-a1"), "cause kept: {m}"),
        other => panic!("{other:?}"),
    }
    // empty workspace: field assertion
    let r = register(&j, "ses-c", "req-cons-0003", Req { ws: "", ..BASE }).await;
    assert!(matches!(r, Err(RegistryError::Constraint(_))), "{r:?}");
    assert_eq!(j.list_agent_sessions("owner").await.unwrap().len(), 1);
}

// ------------------------------------------------------------------------------------------- F7

async fn restart(db: &mut Db) {
    if let Some(mut c) = db.child.take() {
        let _ = c.kill().await;
    }
    db.spawn().await;
}

/// `(attempt_no, phase, ended_ms)` rows and an optional claim target.
struct Shape {
    name: &'static str,
    /// `None`: no session row at all.
    status: Option<&'static str>,
    attempts: &'static [(i64, &'static str, i64)],
    claim: Option<&'static str>,
    /// After migration.
    want_claim: Option<&'static str>,
    want_status: &'static str,
    codes: &'static [&'static str],
    opens: bool,
}

/// Every historical contradiction of the R2C work order. `@x` names the attempt of shape `x`.
const SHAPES: &[Shape] = &[
    Shape {
        name: "endzero", // COMPLETED with ended_ms = 0
        status: Some("completed"),
        attempts: &[(1, "COMPLETED", 0)],
        claim: None,
        want_claim: None,
        want_status: "completed",
        codes: &["ended_without_time"],
        opens: true,
    },
    Shape {
        name: "unkended", // UNKNOWN with ended_ms > 0
        status: Some("unknown"),
        attempts: &[(1, "UNKNOWN", 77)],
        claim: None,
        want_claim: Some("1"),
        want_status: "unknown",
        codes: &["contradictory_final_info_reset"],
        opens: false,
    },
    Shape {
        name: "cuended", // CANCEL_UNVERIFIED with ended_ms > 0
        status: Some("cancel_unverified"),
        attempts: &[(1, "CANCEL_UNVERIFIED", 77)],
        claim: None,
        want_claim: Some("1"),
        want_status: "cancel_unverified",
        codes: &["legacy_cancel_unverified_ended_reset"],
        opens: false,
    },
    Shape {
        name: "twoopen", // two open attempts
        status: Some("running"),
        attempts: &[(1, "RUNNING", 0), (2, "RUNNING", 0)],
        claim: Some("1"),
        want_claim: Some("1"),
        want_status: "running",
        codes: &["unresolved_attempt_without_claim"],
        opens: false,
    },
    Shape {
        name: "nosession", // attempt without session
        status: None,
        attempts: &[(1, "RUNNING", 0)],
        claim: None,
        want_claim: None,
        want_status: "",
        codes: &["orphan_attempt"],
        opens: false,
    },
    Shape {
        name: "noattempt", // claim without attempt
        status: Some("completed"),
        attempts: &[(1, "COMPLETED", 5)],
        claim: Some("@gone"),
        want_claim: Some("@gone"),
        want_status: "completed",
        codes: &["orphan_claim"],
        opens: false,
    },
    Shape {
        name: "foreign", // claim on an attempt of another session, which has ended
        status: Some("completed"),
        attempts: &[(1, "COMPLETED", 5)],
        claim: Some("@endzero"),
        want_claim: Some("@endzero"),
        want_status: "completed",
        codes: &["foreign_claim"],
        opens: false,
    },
    Shape {
        name: "noclaim", // active attempt without claim
        status: Some("running"),
        attempts: &[(1, "COMPLETED", 5), (2, "RUNNING", 0)],
        claim: None,
        want_claim: Some("2"),
        want_status: "running",
        codes: &["claim_restored"],
        opens: false,
    },
    Shape {
        name: "conflict", // session state contradicts its attempt
        status: Some("running"),
        attempts: &[(1, "FAILED", 5)],
        claim: None,
        want_claim: None,
        want_status: "failed",
        codes: &["session_state_resynced"],
        opens: true,
    },
    Shape {
        name: "staleclaim", // claim on its own ended attempt
        status: Some("completed"),
        attempts: &[(1, "COMPLETED", 5)],
        claim: Some("1"),
        want_claim: None,
        want_status: "completed",
        codes: &["stale_claim_released"],
        opens: true,
    },
    Shape {
        name: "hollow", // session without attempt
        status: Some("created"),
        attempts: &[],
        claim: None,
        want_claim: None,
        want_status: "created",
        codes: &["session_without_attempt"],
        opens: false,
    },
];

/// Values only a pre-v4 database can hold: v4 added the constraint.
const E03_ONLY: &[Shape] = &[
    Shape {
        name: "oddphase",
        status: Some("running"),
        attempts: &[(1, "EscapeDetected", 9)],
        claim: None,
        want_claim: Some("1"),
        want_status: "unknown",
        codes: &[
            "contradictory_final_info_reset",
            "session_state_resynced",
            "unrecognised_phase",
        ],
        opens: false,
    },
    Shape {
        name: "oddstatus",
        status: Some("weird"),
        attempts: &[(1, "COMPLETED", 5)],
        claim: None,
        want_claim: None,
        want_status: "completed",
        codes: &["session_state_resynced", "unrecognised_status"],
        opens: true,
    },
];

fn claim_target(set: &str, name: &str, claim: &str) -> String {
    match claim.strip_prefix('@') {
        Some(other) => format!("{set}-{other}-a1"),
        None => format!("{set}-{name}-a{claim}"),
    }
}

/// Write the shapes with raw SQL, using only columns every version has.
async fn damage(db: &Db, set: &str, shapes: &[Shape], with_claims: bool) {
    let mut q = String::new();
    for s in shapes {
        let sid = format!("{set}-{}", s.name);
        if let Some(status) = s.status {
            q += &format!(
                "CREATE agent_session SET sid='{sid}', owner_principal='owner', \
                 client_request_id='req-{sid}', workspace_id='ws-1', workspace_name='proj', \
                 runtime='opencode', native_session_id='ses_n', model='', status='{status}', \
                 title='t', created_ms=1, last_activity_ms=1, event_cursor=0;"
            );
        }
        for (no, phase, ended) in s.attempts {
            q += &format!(
                "CREATE execution_attempt SET attempt_id='{sid}-a{no}', sid='{sid}', \
                 attempt_no={no}, executor_session_id='exec-{sid}-{no}', \
                 command_id='hq-{sid}-a{no}', client_request_id='req-{sid}-{no}', \
                 prompt='old', phase='{phase}', native_session_id='', started_ms=1, \
                 ended_ms={ended}, last_seq=3, output='history', output_truncated=false, \
                 exit_json='{{\"old\":1}}', report_json='', spawn_count=1;"
            );
        }
        if let Some(claim) = s.claim.filter(|_| with_claims) {
            q += &format!(
                "CREATE session_active_attempt SET sid='{sid}', attempt_id='{}', attempt_no=1, \
                 claimed_ms=1;",
                claim_target(set, s.name, claim)
            );
        }
    }
    sql(db, &q).await;
}

async fn codes(j: &Journal, sid: &str) -> Vec<String> {
    let found = j.list_diagnostics(sid).await.unwrap();
    let mut codes: Vec<_> = found.into_iter().map(|d| d.code).collect();
    codes.sort();
    codes
}

async fn check(j: &Journal, set: &str, shapes: &[Shape], with_claims: bool, ctx: &str) {
    for s in shapes {
        let sid = format!("{set}-{}", s.name);
        let ctx = format!("{ctx} {sid}");
        // Shapes that are about a claim row need one; a pre-v4 database has none.
        if s.claim.is_some() && !with_claims {
            continue;
        }
        let claim = j.active_claim(&sid).await.unwrap().map(|c| c.attempt_id);
        let want = s.want_claim.map(|c| claim_target(set, s.name, c));
        assert_eq!(claim, want, "{ctx}");
        // Before v4 there were no claims, so giving one is the migration, not a repair.
        let expected: Vec<_> = s
            .codes
            .iter()
            .filter(|c| with_claims || **c != "claim_restored")
            .copied()
            .collect();
        assert_eq!(codes(j, &sid).await, expected, "{ctx}");
        let session = j.get_agent_session(&sid).await.unwrap();
        assert_eq!(
            session.map_or(String::new(), |x| x.status),
            s.want_status,
            "{ctx}"
        );
        // Work history and evidence are untouched.
        for (no, phase, _) in s.attempts {
            let a = j
                .get_attempt(&format!("{sid}-a{no}"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (a.output.as_str(), a.exit_json.as_str(), a.last_seq),
                ("history", "{\"old\":1}", 3)
            );
            assert_eq!(a.executor_instance_id, "", "unknown stays unknown: {ctx}");
            let known = AttemptPhase::parse(phase).unwrap_or(AttemptPhase::Unknown);
            assert_eq!(a.attempt_phase(), known, "{ctx}");
        }
    }
}

/// No shape that is unsafe lets a new attempt in; `opens` shapes do, once.
async fn check_opening(j: &Journal, set: &str, shapes: &[Shape], with_claims: bool) {
    for s in shapes {
        if s.claim.is_some() && !with_claims {
            continue;
        }
        let sid = format!("{set}-{}", s.name);
        let next = s.attempts.len() as i64 + 1;
        for no in 1..=next {
            let safe = s.opens && no == next;
            let got = open(j, &sid, no, &format!("req-open-{sid}-{no}")).await;
            match got {
                Ok(OpenOutcome::Opened) => assert!(safe, "{sid} opened attempt {no}"),
                // Refused by decision, not because some constraint happened to stop the write.
                Ok(refused) => assert!(!safe, "{sid} stayed closed: {refused:?}"),
                Err(RegistryError::NotFound(_)) => assert!(s.status.is_none(), "{sid}"),
                Err(e) => panic!("{sid} attempt {no}: {e:?}"),
            }
        }
        for a in j.list_attempts(&sid).await.unwrap() {
            let sendable = j.may_dispatch(&a.attempt_id).await.unwrap_or(false);
            assert_eq!(sendable, s.opens && a.attempt_no == next, "{sid} {a:?}");
        }
    }
}

async fn all_diagnostics(db: &Db) -> BTreeSet<String> {
    let mut r = db
        .raw()
        .await
        .query("SELECT VALUE string::concat(diag_id, ' ', <string>created_ms) FROM registry_diagnostic;")
        .await
        .unwrap();
    let rows: Vec<String> = r.take(0).unwrap();
    let n = rows.len();
    let set: BTreeSet<String> = rows.into_iter().collect();
    assert_eq!(set.len(), n, "duplicate diagnostic");
    set
}

const V8_FIELDS: [&str; 18] = [
    "command_type",
    "request_id",
    "hq_session_id",
    "attempt_id",
    "workspace_id",
    "target",
    "reason",
    "result_json",
    "ledger_ref",
    "ledger_head",
    "executor_instance_id",
    "legacy_state",
    "seq",
    "send_count",
    "ledger_entries",
    "created_ms",
    "dispatched_ms",
    "updated_ms",
];

/// Take a fully migrated, empty database back to the schema of an older version.
async fn downgrade(db: &Db, version: i64) {
    let mut q = String::from("REMOVE FIELD disturbance_json ON execution_attempt; DEFINE FIELD OVERWRITE state ON command_intent TYPE string;");
    q += "REMOVE INDEX command_intent_session ON command_intent; REMOVE TABLE resource_guard; \
          REMOVE TABLE work_queue; REMOVE TABLE workspace_writer;";
    for name in [
        "cpu_milli",
        "memory_bytes",
        "pids",
        "policy_rev",
        "instance_id",
    ] {
        q += &format!("REMOVE FIELD res_{name} ON execution_attempt;");
    }
    for name in V8_FIELDS {
        q += &format!("REMOVE FIELD {name} ON command_intent;");
    }
    if version < 7 {
        q += "REMOVE FIELD legacy_status ON agent_session; \
              REMOVE FIELD request_digest ON agent_session; \
              REMOVE FIELD legacy_phase ON execution_attempt;";
    }
    if version < 6 {
        q += "REMOVE FIELD executor_instance_id ON execution_attempt;";
    }
    if version < 5 {
        q += "REMOVE FIELD legacy_ended_ms ON execution_attempt; REMOVE TABLE registry_diagnostic;";
    }
    q += &format!("DELETE schema_version WHERE version > {version};");
    sql(db, &q).await;
}

/// T12, T13, T14, T16: every shape, starting from every released schema version.
async fn shapes_from(version: i64) {
    let db = Db::start().await;
    let j = db.journal().await;
    if version == 3 {
        j.ensure_schema().await.unwrap();
        j.migrate_v2().await.unwrap();
        j.migrate_v3().await.unwrap();
        damage(&db, "old", E03_ONLY, false).await;
    } else {
        j.migrate().await.unwrap();
        if version < 8 {
            downgrade(&db, version).await;
        }
    }
    let with_claims = version > 3;
    let ctx = format!("from v{version}");
    damage(&db, "old", SHAPES, with_claims).await;
    j.migrate().await.unwrap_or_else(|e| panic!("{ctx}: {e}"));
    check(&j, "old", SHAPES, with_claims, &ctx).await;
    let first = all_diagnostics(&db).await;
    for _ in 0..2 {
        j.migrate().await.unwrap();
        assert_eq!(all_diagnostics(&db).await, first, "{ctx}: repeated");
    }
    check(&j, "old", SHAPES, with_claims, &ctx).await;
    if version == 3 {
        check(&j, "old", E03_ONLY, false, &ctx).await;
        check_opening(&j, "old", E03_ONLY, false).await;
        let mut r = db
            .raw()
            .await
            .query(
                "SELECT VALUE legacy_phase FROM execution_attempt WHERE sid='old-oddphase'; \
                 SELECT VALUE legacy_status FROM agent_session WHERE sid='old-oddstatus'; \
                 SELECT VALUE legacy_ended_ms FROM execution_attempt WHERE sid='old-oddphase';",
            )
            .await
            .unwrap();
        let kept: (Option<String>, Option<String>, Option<i64>) =
            (r.take(0).unwrap(), r.take(1).unwrap(), r.take(2).unwrap());
        assert_eq!(
            kept,
            (Some("EscapeDetected".into()), Some("weird".into()), Some(9)),
            "original values are kept"
        );
    }
    check_opening(&j, "old", SHAPES, with_claims).await;
    let mut r = db
        .raw()
        .await
        .query("SELECT VALUE version FROM schema_version ORDER BY version;")
        .await
        .unwrap();
    let versions: Vec<i64> = r.take(0).unwrap();
    assert_eq!(
        versions,
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17],
        "{ctx}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t12_t16_damaged_rows_from_e03() {
    shapes_from(3).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t12_t16_damaged_rows_from_v4() {
    shapes_from(4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t12_t16_damaged_rows_from_v5() {
    shapes_from(5).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t12_t16_damaged_rows_from_v6_and_v7() {
    tokio::join!(shapes_from(6), shapes_from(7));
}

/// T15: ambiguous data is still blocked after the database was killed and everything restarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t15_ambiguous_rows_stay_blocked_after_restarts() {
    let (mut db, j) = setup().await;
    damage(&db, "old", SHAPES, true).await;
    j.migrate().await.unwrap();
    let before = all_diagnostics(&db).await;
    for _ in 0..2 {
        restart(&mut db).await;
        let j = db.journal().await;
        j.migrate().await.unwrap();
        check(&j, "old", SHAPES, true, "restarted").await;
        assert_eq!(all_diagnostics(&db).await, before);
    }
    check_opening(&db.journal().await, "old", SHAPES, true).await;
}

/// T17: the start is interrupted at many different points. The next start always arrives at the
/// result of an uninterrupted one, including every diagnostic.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t17_interrupted_migration_is_completed_by_the_next_start() {
    let (db, j) = setup().await;
    damage(&db, "full", SHAPES, true).await;
    let t0 = Instant::now();
    j.migrate().await.unwrap();
    let whole = t0.elapsed();
    check(&j, "full", SHAPES, true, "uninterrupted").await;
    let mut interrupted = 0;
    const ROUNDS: u32 = 14;
    for round in 0..ROUNDS {
        let set = format!("cut{round}");
        damage(&db, &set, SHAPES, true).await;
        // Dropping the future is a crash: what was sent may still commit, nothing follows it.
        let limit = whole * (2 * round + 1) / (2 * ROUNDS);
        let victim = db.journal().await;
        if tokio::time::timeout(limit, victim.migrate()).await.is_err() {
            interrupted += 1;
        }
        drop(victim);
        j.migrate().await.unwrap();
        check(&j, &set, SHAPES, true, &format!("cut after {limit:?}")).await;
    }
    assert!(interrupted >= ROUNDS / 2, "only {interrupted} were cut");
    all_diagnostics(&db).await;
}

/// One row the database refuses to change does not stop the start, is recorded, and its session
/// stays closed; the other rows are migrated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_one_bad_row_does_not_stop_the_start() {
    let (db, j) = setup().await;
    damage(&db, "old", SHAPES, true).await;
    sql(
        &db,
        "DEFINE EVENT stuck ON execution_attempt WHEN $after.sid = 'old-unkended' \
         THEN { THROW 'cannot be written' };",
    )
    .await;
    j.migrate().await.expect("the start goes on");
    let bad = j.list_diagnostics("old-unkended").await.unwrap();
    assert!(
        bad.iter()
            .any(|d| d.code == "row_not_migrated" && d.detail.contains("cannot be written")),
        "{bad:?}"
    );
    assert_eq!(
        open(&j, "old-unkended", 2, "req-bad-row-1").await,
        Ok(OpenOutcome::Unresolved)
    );
    let others: Vec<&Shape> = SHAPES.iter().filter(|s| s.name != "unkended").collect();
    for s in others {
        check(&j, "old", std::slice::from_ref(s), true, "beside a bad row").await;
    }
    // Once the row can be written again, the next start repairs it.
    sql(&db, "REMOVE EVENT stuck ON execution_attempt;").await;
    j.migrate().await.unwrap();
    let a = j.get_attempt("old-unkended-a1").await.unwrap().unwrap();
    assert_eq!((a.phase.as_str(), a.ended_ms), ("UNKNOWN", 0));
    let s = j.get_agent_session("old-unkended").await.unwrap().unwrap();
    assert_eq!(s.execution_state(), ExecutionState::Unknown);
}

/// A random workspace id without a letter is still text (1 in 1800 has none).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_workspace_id_of_digits_is_found_again() {
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    for id in [
        "1234567890123456",
        "0000000000000012",
        "1234567e90123456",
        "55da9bef77541853",
    ] {
        j.create_workspace(id, "owner", id, &format!("/{id}"))
            .await
            .unwrap();
        assert_eq!(
            j.get_workspace(id).await.unwrap().map(|w| w.rid),
            Some(id.to_string())
        );
    }
}

/// E04.06, schema v8: intents of older versions become commands. Nothing recorded whether they were
/// sent, so one without an execution is uncertain, never "not sent" and never "without effect". Only
/// an attempt that never got an intent is certainly unsent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0406_older_intents_become_commands_that_claim_no_more_than_was_known() {
    use agent_hq_backend::command_ledger::absence_is_proof;
    let db = Db::start().await;
    let j = db.journal().await;
    j.migrate().await.unwrap();
    downgrade(&db, 7).await;
    let mut q = String::new();
    // name, attempt phase, intent state, execution
    let rows = [
        ("done", "COMPLETED", Some("COMPLETED"), "x-done"),
        ("stopped", "CANCELLED", Some("CANCELLED"), "x-stopped"),
        ("broke", "FAILED", Some("FAILED"), "x-broke"),
        ("runs", "RUNNING", Some("EXECUTING"), "x-runs"),
        ("maybe", "REQUESTED", Some("REQUESTED"), ""),
        ("lagging", "COMPLETED", Some("EXECUTING"), "x-lagging"),
        ("unsent", "REQUESTED", None, ""),
        ("odd", "UNKNOWN", None, ""),
    ];
    for (name, phase, intent, exec) in rows {
        let ended = if ["COMPLETED", "CANCELLED", "FAILED"].contains(&phase) {
            9
        } else {
            0
        };
        q += &format!(
            "CREATE agent_session SET sid='{name}', owner_principal='owner', \
             client_request_id='req-{name}', workspace_id='ws-1', workspace_name='proj', \
             runtime='opencode', native_session_id='', model='', status='running', title='t', \
             created_ms=1, last_activity_ms=1, event_cursor=0; \
             CREATE execution_attempt SET attempt_id='{name}-a1', sid='{name}', attempt_no=1, \
             executor_session_id='{exec}', command_id='hq-{name}-a1', \
             client_request_id='req-{name}', prompt='old', phase='{phase}', \
             native_session_id='', started_ms=1, ended_ms={ended}, last_seq=0, output='', \
             output_truncated=false, exit_json='', report_json='', spawn_count=0;"
        );
        if let Some(state) = intent {
            q += &format!(
                "CREATE command_intent SET command_id='hq-{name}-a1', principal='owner', \
                 session_id='{exec}', payload_hash='h-{name}', state='{state}', \
                 permission_revision=1, revoked=false;"
            );
        }
    }
    q += "CREATE command_intent SET command_id='plain', principal='owner', session_id='', \
          payload_hash='h', state='REQUESTED', permission_revision=1, revoked=false;";
    sql(&db, &q).await;
    j.migrate().await.unwrap();
    let mut seen = Vec::new();
    for (name, ..) in rows {
        let c = j.command(&format!("hq-{name}-a1")).await.unwrap().unwrap();
        assert_eq!(
            (c.hq_session_id.as_str(), c.principal.as_str()),
            (name, "owner"),
            "{c:?}"
        );
        assert_eq!(c.attempt_id, format!("{name}-a1"));
        let nothing = serde_json::json!({"ref": "", "entries": 9, "purged_until_ms": 0});
        assert!(
            !absence_is_proof(&c, &nothing),
            "an old command has no binding: {c:?}"
        );
        seen.push((name, c.state));
    }
    let want = [
        ("done", "COMPLETED"),
        ("stopped", "COMPLETED"),
        ("broke", "FAILED"),
        ("runs", "APPLIED"),
        ("maybe", "UNCERTAIN"),
        ("lagging", "COMPLETED"),
        ("unsent", "ACCEPTED"),
        ("odd", "UNCERTAIN"),
    ]
    .map(|(n, s)| (n, s.to_string()));
    assert_eq!(seen, want);
    let plain = j.command("plain").await.unwrap().unwrap();
    assert_eq!(
        (plain.state.as_str(), plain.payload_hash.as_str()),
        ("UNCERTAIN", "h")
    );
    assert_eq!(plain.command_type, "execution.start");
    // Repeating the migration changes nothing.
    let before = format!("{:?}", j.session_commands("runs").await.unwrap());
    j.migrate().await.unwrap();
    let after = format!("{:?}", j.session_commands("runs").await.unwrap());
    assert_eq!(after, before);
}
