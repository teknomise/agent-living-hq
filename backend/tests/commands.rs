//! AHQ-E04.06: command ledger and deduplication, over HTTP with real processes (SurrealDB,
//! Executor, Control Plane) and a fake runtime. T-numbers are those of the work order. "One
//! effect" is always counted at the runtime (its own log, the Executor's spawn counter), not in the
//! ledger that is under test.

#![allow(dead_code)]
include!("support/session_harness.rs");

use agent_hq_backend::command_ledger::{CommandOut, CommandState};
use agent_hq_backend::queue_store::Admitted;
use agent_hq_backend::session_store::Reservation;
use agent_hq_backend::workspace::Place;

const WS: &str = "e03-ws";

async fn server() -> (Harness, String, String) {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, WS).await;
    (h, cookie, wid)
}

fn body(wid: &str, prompt: &str, crid: &str) -> Value {
    json!({"workspace_id": wid, "prompt": prompt, "client_request_id": crid})
}

async fn create(h: &Harness, cookie: &str, wid: &str, prompt: &str, crid: &str) -> String {
    let (s, v) = h
        .call(cookie, "POST", "/sessions", Some(&body(wid, prompt, crid)))
        .await;
    assert_eq!(s, 201, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn post(h: &Harness, cookie: &str, sid: &str, path: &str, b: Value) -> (u16, Value) {
    let path = format!("/sessions/{sid}/{path}");
    h.call(cookie, "POST", &path, Some(&b)).await
}

async fn reply(h: &Harness, cookie: &str, sid: &str, rid: &str, d: &str) -> (u16, Value) {
    let path = format!("permissions/{rid}/reply");
    post(h, cookie, sid, &path, json!({"decision": d})).await
}

async fn commands(h: &Harness, cookie: &str, sid: &str) -> Vec<Value> {
    let (s, v) = h
        .call(cookie, "GET", &format!("/sessions/{sid}/commands"), None)
        .await;
    assert_eq!(s, 200, "{v}");
    let all = v["commands"].as_array().unwrap().clone();
    // Whatever happens in a test: no command is ever sent more than once.
    for c in &all {
        assert!(c["send_count"].as_i64().unwrap() <= 1, "{c}");
    }
    all
}

async fn of_type(h: &Harness, cookie: &str, sid: &str, kind: &str) -> Vec<Value> {
    let mut all = commands(h, cookie, sid).await;
    all.retain(|c| c["type"] == kind);
    all
}

/// Wait for the runtime's permission request: (request id, attempt id).
async fn asked(h: &Harness, cookie: &str, sid: &str) -> (String, String) {
    let t0 = Instant::now();
    loop {
        let (_, v) = h
            .call(cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        if let Some(p) = v["pending_permissions"].as_array().and_then(|a| a.first()) {
            let text = |k: &str| p[k].as_str().unwrap().to_string();
            return (text("id"), text("attempt_id"));
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "never asked: {v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn log_count(h: &Harness, prefix: &str) -> usize {
    oc_log(h).lines().filter(|l| l.starts_with(prefix)).count()
}

/// The ledger binding of `like`, under a possibly different identity.
fn binding(like: &CommandOut, reference: &str) -> Value {
    json!({"ref": reference, "entries": like.ledger_entries, "head": like.ledger_head})
}

fn code(v: &Value) -> &str {
    v["error_code"].as_str().unwrap_or("")
}

fn signal(child: &Option<Child>, sig: i32) {
    let pid = child.as_ref().unwrap().id().unwrap() as i32;
    assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
}

async fn only_command(h: &Harness) -> Option<CommandOut> {
    let j = r2a_journal(h).await;
    let sessions = j.list_agent_sessions("owner").await.unwrap();
    let s = sessions.first()?;
    j.session_commands(&s.sid).await.unwrap().into_iter().next()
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

async fn kill_server(h: &mut Harness) {
    let mut child = h.server.take().unwrap();
    let _ = child.kill().await;
}

async fn restart_executor(h: &mut Harness, between: impl FnOnce(&Harness)) {
    let mut child = h.executor.take().unwrap();
    let _ = child.kill().await;
    between(h);
    h.spawn_executor().await;
}

const ONE: &str = "Create ONE.txt containing exactly ONE_OK.";
const TWO: &str = "Create TWO.txt containing exactly TWO_OK.";
const ASK: &str = "ASK Create ASKED.txt containing exactly ASKED_OK.";

// ------------------------------------------------------------------ stored first, sent once

/// T01 + T06: while the Executor cannot take it, the command is stored with everything needed to
/// trace it, and marked as not sent. It waits in the queue (E04.03), so the next Control Plane sends
/// it, once, and the browser's own repetition adds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t06_intent_is_stored_first_and_sent_once_after_a_crash() {
    let (mut h, cookie, wid) = server().await;
    signal(&h.executor, libc::SIGSTOP);
    let request = body(&wid, ONE, "req-t01-0001");
    let c = tokio::select! {
        _ = h.call(&cookie, "POST", "/sessions", Some(&request)) => panic!("answered while the Executor was stopped"),
        c = until("stored command", 8, || only_command(&h)) => c,
    };
    assert_eq!(c.command_state(), CommandState::Accepted, "{c:?}");
    assert_eq!((c.send_count, c.dispatched_ms), (0, 0), "{c:?}");
    assert_eq!(c.command_type, "session.create");
    assert_eq!(
        (c.principal.as_str(), c.request_id.as_str()),
        ("owner", "req-t01-0001")
    );
    assert_eq!(c.workspace_id, wid);
    assert_eq!(c.attempt_id, format!("{}-a1", c.hq_session_id));
    assert!(!c.payload_hash.is_empty() && c.created_ms > 0, "{c:?}");
    assert!(
        !format!("{c:?}").contains("ONE.txt"),
        "content is not copied: {c:?}"
    );

    kill_server(&mut h).await;
    signal(&h.executor, libc::SIGCONT);
    h.spawn_server().await;
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!((s, &v["id"]), (200, &json!(c.hq_session_id)), "{v}");
    h.wait_session(&cookie, &c.hq_session_id, "completed", 40)
        .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (1, 1));
    let after = commands(&h, &cookie, &c.hq_session_id).await;
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0]["command_id"], json!(c.command_id));
    assert_eq!(after[0]["state"], json!("COMPLETED"));
}

/// T02: eight simultaneous identical requests: one session, one command, one runtime prompt. The
/// same for a follow-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t02_eight_identical_requests_have_one_effect() {
    let (h, cookie, wid) = server().await;
    let request = body(&wid, ONE, "req-t02-0001");
    let calls = (0..8).map(|_| h.call(&cookie, "POST", "/sessions", Some(&request)));
    let answers = futures_util::future::join_all(calls).await;
    let sid = answers[0].1["id"].as_str().unwrap().to_string();
    for (s, v) in &answers {
        assert!([200, 201].contains(s), "{s} {v}");
        assert_eq!(v["id"], json!(sid));
    }
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let message = json!({"prompt": TWO, "client_request_id": "req-t02-0002"});
    let calls = (0..8).map(|_| post(&h, &cookie, &sid, "messages", message.clone()));
    for (s, v) in futures_util::future::join_all(calls).await {
        assert!([200, 201].contains(&s), "{s} {v}");
    }
    until("both done", 40, || async {
        let all = commands(&h, &cookie, &sid).await;
        (all.len() == 2 && all.iter().all(|c| c["state"] == "COMPLETED")).then_some(())
    })
    .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (2, 2));
}

/// T02: the twin of a follow-up creates the instruction between the look for an earlier answer and
/// the look at the session; the pause makes that moment certain. It gets the same answer, not a
/// refusal for an instruction that is its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t02_a_twin_created_in_between_is_answered_as_itself() {
    let (mut h, _, wid) = server().await;
    h.server_env = vec![("AHQ_TEST_PAUSE_AFTER_REPLAY_CHECK_MS", "600".into())];
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let sid = create(&h, &cookie, &wid, ONE, "req-t02b-0001").await;
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let message = json!({"prompt": "HOLD", "client_request_id": "req-t02b-0002"});
    let first = post(&h, &cookie, &sid, "messages", message.clone());
    let second = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        post(&h, &cookie, &sid, "messages", message.clone()).await
    };
    for (s, v) in <[_; 2]>::from(tokio::join!(first, second)) {
        assert!([200, 201, 202].contains(&s), "{s} {v}");
    }
    assert_eq!(commands(&h, &cookie, &sid).await.len(), 2);
}

/// T03: one id, one command: another content, or another kind of command, is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_an_id_cannot_be_used_for_something_else() {
    let (h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ONE, "req-t03-0001").await;
    let refused = |(s, v): (u16, Value)| {
        assert_eq!((s, code(&v)), (409, "REQUEST_ID_REUSED"), "{v}");
    };
    let other = body(&wid, TWO, "req-t03-0001");
    refused(h.call(&cookie, "POST", "/sessions", Some(&other)).await);
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let hold = json!({"prompt": "HOLD here", "client_request_id": "req-t03-0002"});
    let (s, v) = post(&h, &cookie, &sid, "messages", hold).await;
    assert_eq!(s, 201, "{v}");
    let changed = json!({"prompt": TWO, "client_request_id": "req-t03-0002"});
    refused(post(&h, &cookie, &sid, "messages", changed).await);
    // An instruction's id for a stop, and a stop's id for an instruction.
    until("the runtime works on it", 30, || async {
        (log_count(&h, "prompt ") == 2).then_some(())
    })
    .await;
    let stop = |id: &str| json!({"client_request_id": id});
    refused(post(&h, &cookie, &sid, "cancel", stop("req-t03-0002")).await);
    let (s, v) = post(&h, &cookie, &sid, "cancel", stop("req-t03-0003")).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    let reuse = json!({"prompt": TWO, "client_request_id": "req-t03-0003"});
    refused(post(&h, &cookie, &sid, "messages", reuse).await);
    assert_eq!((h.spawn_count(), log_count(&h, "interrupt ")), (2, 1));
    for bad in [json!("x"), json!({"client_request_id": "short"})] {
        assert_eq!(post(&h, &cookie, &sid, "cancel", bad).await.0, 400);
    }
}

/// T04: the browser goes away in the middle of a request. The command is carried out and stored all
/// the same; the reconnected browser's repetition gets that result.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_a_browser_that_disconnects_and_repeats_gets_the_same_command() {
    let (h, cookie, wid) = server().await;
    let request = body(&wid, ONE, "req-t04-0001");
    signal(&h.executor, libc::SIGSTOP);
    tokio::select! {
        _ = h.call(&cookie, "POST", "/sessions", Some(&request)) => panic!("not expected"),
        _ = until("stored command", 8, || only_command(&h)) => {}
    }
    // The connection is closed now; only then can the Executor answer.
    tokio::time::sleep(Duration::from_millis(300)).await;
    signal(&h.executor, libc::SIGCONT);
    let sent = until("finished without the browser", 20, || async {
        only_command(&h)
            .await
            .filter(|c| c.command_state() == CommandState::Applied || c.command_state().is_final())
    })
    .await;
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!((s, &v["id"]), (200, &json!(sent.hq_session_id)), "{v}");
    h.wait_session(&cookie, &sent.hq_session_id, "completed", 40)
        .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (1, 1));
}

/// T05 + T09 + T17: every kind of command, repeated after a restart of the Control Plane and then of
/// the Executor, gets its earlier result; nothing runs again and the history is unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_t09_t17_replays_and_history_survive_restarts_of_both_sides() {
    let (mut h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ASK, "req-t05-0001").await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    assert_eq!(reply(&h, &cookie, &sid, &rid, "once").await.0, 200);
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let hold = json!({"prompt": "HOLD here", "client_request_id": "req-t05-0002"});
    assert_eq!(
        post(&h, &cookie, &sid, "messages", hold.clone()).await.0,
        201
    );
    h.wait_session(&cookie, &sid, "running", 40).await;
    let stop = json!({"client_request_id": "req-t05-0003"});
    let (s, v) = post(&h, &cookie, &sid, "cancel", stop.clone()).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");

    let history = commands(&h, &cookie, &sid).await;
    let short: Vec<_> = history
        .iter()
        .map(|c| (c["type"].as_str().unwrap(), c["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        short,
        [
            ("session.create", "COMPLETED"),
            ("session.permission", "COMPLETED"),
            ("session.message", "COMPLETED"),
            ("session.stop", "COMPLETED"),
        ]
    );
    assert_eq!(history[1]["decision"], json!("once"));
    let effects = (h.spawn_count(), oc_log(&h));

    for executor_too in [false, true] {
        h.restart_server_sigkill().await;
        if executor_too {
            restart_executor(&mut h, |_| ()).await;
        }
        assert_eq!(commands(&h, &cookie, &sid).await, history);
        let first = body(&wid, ASK, "req-t05-0001");
        let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&first)).await;
        assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
        let (s, v) = post(&h, &cookie, &sid, "messages", hold.clone()).await;
        assert_eq!(s, 200, "{v}");
        // The permission belonged to the first attempt; it is not applied to the second one.
        let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
        assert_eq!((s, code(&v)), (409, "STALE_COMMAND"), "{v}");
        let (s, v) = post(&h, &cookie, &sid, "cancel", stop.clone()).await;
        assert_eq!((s, &v["replayed"]), (200, &json!(true)), "{v}");
        assert_eq!(v["cancellation"]["stop_verified"], json!(true), "{v}");
        assert_eq!(commands(&h, &cookie, &sid).await, history);
        assert_eq!((h.spawn_count(), oc_log(&h)), effects);
    }
}

// ------------------------------------------------------------------ ambiguous outcomes

/// T07: the Control Plane dies after the Executor started the process and before that was stored.
/// The command is found again by its id; the same execution goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_crash_between_dispatch_and_acknowledgement() {
    let (mut h, cookie, wid) = server().await;
    r2b_sql(
        &h,
        "DEFINE EVENT slow ON command_intent WHEN $after.state = 'APPLIED' THEN { sleep(6s) };",
    )
    .await;
    let request = body(&wid, ONE, "req-t07-0001");
    tokio::select! {
        (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)) => panic!("not expected: {s} {v}"),
        _ = until("spawned", 10, || async { (h.spawn_count() == 1).then_some(()) }) => {}
    }
    kill_server(&mut h).await;
    let c = only_command(&h).await.unwrap();
    assert_eq!(
        c.command_state(),
        CommandState::Dispatched,
        "sent, not acknowledged: {c:?}"
    );
    r2b_sql(&h, "REMOVE EVENT slow ON command_intent;").await;
    h.spawn_server().await;
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!((s, &v["id"]), (200, &json!(c.hq_session_id)), "{v}");
    h.wait_session(&cookie, &c.hq_session_id, "completed", 40)
        .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (1, 1));
    let after = commands(&h, &cookie, &c.hq_session_id).await;
    assert_eq!(
        (after.len(), &after[0]["state"]),
        (1, &json!("COMPLETED")),
        "{after:?}"
    );
}

/// Leaves a command that the database calls sent and the Executor never received; the Control Plane
/// is down afterwards. A first, finished session provides the ledger binding.
async fn lost_on_the_way(h: &mut Harness, cookie: &str, wid: &str, crid: &str) -> CommandOut {
    let done = create(h, cookie, wid, ONE, &format!("{crid}-first")).await;
    h.wait_session(cookie, &done, "completed", 40).await;
    // A second one: its binding counts the ledger entries of the first.
    let next = json!({"prompt": ONE, "client_request_id": format!("{crid}-second")});
    assert_eq!(post(h, cookie, &done, "messages", next).await.0, 201);
    h.wait_session(cookie, &done, "completed", 40).await;
    let j = r2a_journal(h).await;
    let bound = j.session_commands(&done).await.unwrap().remove(1);
    assert!(bound.ledger_ref.starts_with("led-"), "{bound:?}");
    signal(&h.executor, libc::SIGSTOP);
    let request = body(wid, TWO, crid);
    let c = tokio::select! {
        _ = h.call(cookie, "POST", "/sessions", Some(&request)) => panic!("not expected"),
        c = until("stored command", 8, || async {
            let all = j.list_agent_sessions("owner").await.unwrap();
            let s = all.iter().find(|s| s.sid != done)?;
            j.session_commands(&s.sid).await.unwrap().into_iter().next()
        }) => c,
    };
    kill_server(h).await;
    // Let go, but not by a Control Plane that would send it.
    let place = Place::of(&h.workspace_root.join("e03-ws")).unwrap();
    let share = Reservation {
        policy_revision: "rp-test".into(),
        ..Default::default()
    };
    let got = j
        .admit_queued(&c.attempt_id, &place, &|_, _| Ok(share.clone()))
        .await
        .unwrap();
    assert_eq!(got, Admitted::Yes);
    assert!(j
        .command_begin(&c.command_id, &binding(&bound, &bound.ledger_ref))
        .await
        .unwrap());
    signal(&h.executor, libc::SIGCONT);
    j.command(&c.command_id).await.unwrap().unwrap()
}

/// T06 + T07 + T16: marked as sent and never received. It is not sent again. After its window the
/// Executor ledger, which provably never saw it, closes the id, and the session is free again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_t16_a_command_lost_on_the_way_is_settled_by_the_ledger_and_never_resent() {
    let (mut h, cookie, wid) = server().await;
    let c = lost_on_the_way(&mut h, &cookie, &wid, "req-t07-lost").await;
    h.spawn_server().await;
    let request = body(&wid, TWO, "req-t07-lost");
    for _ in 0..3 {
        let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
        assert_eq!((s, &v["id"]), (200, &json!(c.hq_session_id)), "{v}");
        assert_ne!(v["status"], json!("completed"));
    }
    let next = json!({"prompt": TWO, "client_request_id": "req-t07-next"});
    let (s, v) = post(&h, &cookie, &c.hq_session_id, "messages", next).await;
    assert_eq!(s, 409, "still claimed: {v}");
    h.wait_session(&cookie, &c.hq_session_id, "failed", 60)
        .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (2, 2));
    let after = commands(&h, &cookie, &c.hq_session_id).await;
    assert_eq!(after[0]["state"], json!("REJECTED"), "{after:?}");
    let ledger = std::fs::read_to_string(h.state_dir.join("ledger.jsonl")).unwrap();
    let closed = |l: &&str| l.contains("voided") && l.contains(&c.command_id);
    assert_eq!(ledger.lines().filter(closed).count(), 1, "the id is closed");
}

/// T15 + T16: the ledger that could prove it is gone (deleted), or an older copy was put back. "Not
/// found" proves nothing there: the outcome stays uncertain, the claim stays, nothing runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_t16_a_deleted_ledger_proves_nothing() {
    changed_ledger("req-t15-del", false, |ledger, _| {
        std::fs::remove_file(ledger).unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_t16_an_older_copy_of_the_ledger_proves_nothing() {
    changed_ledger("req-t15-old", false, |ledger, old| {
        std::fs::write(ledger, old).unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_t16_an_older_copy_of_the_ledger_proves_nothing_after_it_has_grown() {
    changed_ledger("req-t15-grown", true, |ledger, old| {
        std::fs::write(ledger, old).unwrap();
        // Without the length kept beside it, only the content tells the copies apart.
        std::fs::remove_file(ledger.with_file_name("epoch.entries")).unwrap()
    })
    .await;
}

async fn changed_ledger(crid: &str, grow: bool, change: impl FnOnce(&PathBuf, &[u8])) {
    let (mut h, cookie, wid) = server().await;
    let ledger = h.state_dir.join("ledger.jsonl");
    let old = std::fs::read(&ledger).unwrap();
    let c = lost_on_the_way(&mut h, &cookie, &wid, crid).await;
    restart_executor(&mut h, |_| change(&ledger, &old)).await;
    h.spawn_server().await;
    if grow {
        // As many entries as before, and more: only their content tells the copies apart.
        for n in 0..12 {
            let echo = json!({"fixture_mode": "echo", "idempotency_key": format!("{crid}-{n}")});
            let (s, v) = h.call(&cookie, "POST", "/executions", Some(&echo)).await;
            assert_eq!(s, 201, "{v}");
        }
        let lines = std::fs::read_to_string(&ledger).unwrap().lines().count() as i64;
        assert!(lines > c.ledger_entries + 5, "{lines} {c:?}");
    }
    let spawns = h.spawn_count();
    // Longer than the window after which a comparable ledger would settle it.
    tokio::time::sleep(Duration::from_secs(34)).await;
    let sid = &c.hq_session_id;
    let (_, v) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(v["status"], json!("unknown"), "{v}");
    let all = commands(&h, &cookie, sid).await;
    assert_eq!(all[0]["state"], json!("UNCERTAIN"), "{all:?}");
    let next = json!({"prompt": TWO, "client_request_id": format!("{crid}-next")});
    let (s, v) = post(&h, &cookie, sid, "messages", next).await;
    assert_eq!((s, code(&v)), (409, "ATTEMPT_UNRESOLVED"), "{v}");
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (spawns, 2));
}

/// T08 + E04.03 T20: the database does not say in time whether "sent" was stored. Then nothing is sent
/// on that ground. The instruction goes back to the queue, or is settled as never sent if the late
/// commit was faster. It is never sent twice, whatever the browser repeats.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_a_database_timeout_with_an_ambiguous_commit_never_sends_twice() {
    let (h, cookie, wid) = server().await;
    r2b_sql(
        &h,
        "DEFINE EVENT slow ON command_intent WHEN $after.state = 'DISPATCHED' THEN { sleep(13s) };",
    )
    .await;
    let request = body(&wid, ONE, "req-t08-0001");
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert!(s == 202 || s >= 500, "{s} {v}");
    let c = only_command(&h).await.unwrap();
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (0, 0));
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!((s, &v["id"]), (200, &json!(c.hq_session_id)), "{v}");
    r2b_sql(&h, "REMOVE EVENT slow ON command_intent;").await;
    let end = until("settled", 90, || async {
        let path = format!("/sessions/{}", c.hq_session_id);
        let (_, v) = h.call(&cookie, "GET", &path, None).await;
        ["completed", "failed"]
            .contains(&v["status"].as_str()?)
            .then_some(v)
    })
    .await;
    let sent = u64::from(end["status"] == "completed");
    let effects = (h.spawn_count(), log_count(&h, "prompt "));
    assert_eq!(effects, (sent, sent as usize), "{end}");
    let after = commands(&h, &cookie, &c.hq_session_id).await;
    assert_eq!((after.len(), &after[0]["send_count"]), (1, &json!(1)));
}

/// T15: no Executor. Nothing is lost or invented: the command waits as not sent, and is sent once
/// when the Executor is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_an_unreachable_executor_leaves_the_command_unsent() {
    let (mut h, cookie, wid) = server().await;
    let mut executor = h.executor.take().unwrap();
    let _ = executor.kill().await;
    let request = body(&wid, ONE, "req-t15-0001");
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!((s, &v["status"]), (202, &json!("queued")), "{v}");
    let c = only_command(&h).await.unwrap();
    assert_eq!(
        (c.command_state(), c.send_count),
        (CommandState::Accepted, 0),
        "{c:?}"
    );
    h.spawn_executor().await;
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&request)).await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, &c.hq_session_id, "completed", 40)
        .await;
    assert_eq!((h.spawn_count(), log_count(&h, "prompt ")), (1, 1));
}

// ------------------------------------------------------------------ permission decisions

/// T10: eight simultaneous approvals reach the runtime once and share one result. Repeating it later
/// returns that result.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t10_duplicate_permission_replies_are_applied_once() {
    let (h, cookie, wid) = server().await;
    let sid = create(
        &h,
        &cookie,
        &wid,
        &format!("SLOWREPLY {ASK}"),
        "req-t10-0001",
    )
    .await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let calls = (0..8).map(|_| reply(&h, &cookie, &sid, &rid, "once"));
    for (s, v) in futures_util::future::join_all(calls).await {
        assert_eq!(s, 200, "{v}");
    }
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!((s, &v["replayed"]), (200, &json!(true)), "{v}");
    assert_eq!(log_count(&h, "reply "), 1, "{}", oc_log(&h));
    let all = of_type(&h, &cookie, &sid, "session.permission").await;
    assert_eq!(
        (all.len(), &all[0]["state"]),
        (1, &json!("COMPLETED")),
        "{all:?}"
    );
}

/// T11: one request, one decision: approve then reject, reject then approve, and both at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t11_a_second_different_decision_is_refused() {
    let (h, cookie, wid) = server().await;
    let file = h.workspace_root.join(WS).join("ASKED.txt");
    for (n, order) in [["once", "reject"], ["reject", "once"]].iter().enumerate() {
        let _ = std::fs::remove_file(&file);
        let sid = create(&h, &cookie, &wid, ASK, &format!("req-t11-000{n}")).await;
        let (rid, _) = asked(&h, &cookie, &sid).await;
        assert_eq!(reply(&h, &cookie, &sid, &rid, order[0]).await.0, 200);
        let end = if order[0] == "once" {
            "completed"
        } else {
            "failed"
        };
        for round in 0..2 {
            let (s, v) = reply(&h, &cookie, &sid, &rid, order[1]).await;
            assert_eq!(
                (s, code(&v)),
                (409, "PERMISSION_ALREADY_DECIDED"),
                "{round} {v}"
            );
            assert_eq!(v["command"]["decision"], json!(order[0]), "{v}");
            h.wait_session(&cookie, &sid, end, 40).await;
        }
        assert_eq!(file.exists(), order[0] == "once");
        assert_eq!(log_count(&h, "reply "), n + 1);
    }
    for n in 0..4 {
        let _ = std::fs::remove_file(&file);
        let before = log_count(&h, "reply ");
        let sid = create(&h, &cookie, &wid, ASK, &format!("req-t11-010{n}")).await;
        let (rid, _) = asked(&h, &cookie, &sid).await;
        let (a, b) = tokio::join!(
            reply(&h, &cookie, &sid, &rid, "once"),
            reply(&h, &cookie, &sid, &rid, "reject")
        );
        let mut both = [a.0, b.0];
        both.sort();
        assert_eq!(both, [200, 409], "{a:?} {b:?}");
        let end = if a.0 == 200 { "completed" } else { "failed" };
        h.wait_session(&cookie, &sid, end, 40).await;
        assert_eq!(
            file.exists(),
            a.0 == 200,
            "the winner's decision is what happened"
        );
        assert_eq!(log_count(&h, "reply "), before + 1);
    }
}

/// T10 + T16: the runtime's answer to the reply is lost. If it was applied, the runtime's own event
/// says so. If it was not, the runtime still asks: that is reported, nothing is repeated by itself,
/// and only the same decision can be made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_t16_a_lost_answer_to_a_decision_is_settled_by_the_runtime() {
    let (h, cookie, wid) = server().await;
    let sid = create(
        &h,
        &cookie,
        &wid,
        &format!("LOSTREPLY {ASK}"),
        "req-t10-lost",
    )
    .await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert!(s == 200 || code(&v) == "COMMAND_UNCERTAIN", "{s} {v}");
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!(s, 200, "{v}");
    let all = of_type(&h, &cookie, &sid, "session.permission").await;
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["reason"], json!("CONFIRMED_BY_RUNTIME"), "{all:?}");
    assert_eq!(log_count(&h, "reply "), 1, "{}", oc_log(&h));

    let sid = create(
        &h,
        &cookie,
        &wid,
        &format!("DEAFREPLY {ASK}"),
        "req-t10-deaf",
    )
    .await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!((s, code(&v)), (502, "STILL_PENDING"), "{v}");
    let (s, v) = reply(&h, &cookie, &sid, &rid, "reject").await;
    assert_eq!((s, code(&v)), (409, "PERMISSION_ALREADY_DECIDED"), "{v}");
    assert_eq!(log_count(&h, "reply "), 1, "nothing was repeated by itself");
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let all = of_type(&h, &cookie, &sid, "session.permission").await;
    let short: Vec<_> = all.iter().map(|c| (&c["state"], &c["reason"])).collect();
    assert_eq!(
        short,
        [
            (&json!("UNCERTAIN"), &json!("STILL_PENDING")),
            (&json!("COMPLETED"), &Value::Null)
        ]
    );
    assert_eq!((log_count(&h, "unheard "), log_count(&h, "reply ")), (1, 2));
}

/// T10 + T16: the Control Plane dies while the runtime is answering. After the restart the command
/// has the result of the one reply that was sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_t16_crash_during_a_decision() {
    let (mut h, cookie, wid) = server().await;
    let sid = create(
        &h,
        &cookie,
        &wid,
        &format!("SLOWREPLY {ASK}"),
        "req-t10-crash",
    )
    .await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let j = r2a_journal(&h).await;
    tokio::select! {
        (s, v) = reply(&h, &cookie, &sid, &rid, "once") => panic!("not expected: {s} {v}"),
        _ = until("sent", 10, || async {
            let all = j.session_commands(&sid).await.unwrap();
            all.iter().any(|c| c.target == rid && c.command_state() == CommandState::Dispatched).then_some(())
        }) => {}
    }
    // Past the reading of the message: a half-read command would be a different case (T07).
    tokio::time::sleep(Duration::from_millis(300)).await;
    kill_server(&mut h).await;
    h.spawn_server().await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "reject").await;
    assert_eq!((s, code(&v)), (409, "PERMISSION_ALREADY_DECIDED"), "{v}");
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!((s, &v["replayed"]), (200, &json!(true)), "{v}");
    h.wait_session(&cookie, &sid, "completed", 40).await;
    assert_eq!((log_count(&h, "reply "), h.spawn_count()), (1, 1));
}

/// T13: an answer to, or a stop of, an earlier attempt never reaches a later one; an answer that
/// comes after the end, or to a request that never existed, does nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t13_commands_of_an_old_attempt_and_expired_replies_do_nothing() {
    let (h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ASK, "req-t13-0001").await;
    let (old_rid, old_attempt) = asked(&h, &cookie, &sid).await;
    let (s, _) = post(&h, &cookie, &sid, "cancel", json!({})).await;
    assert_eq!(s, 200);
    let interrupts = log_count(&h, "interrupt ");
    let (s, v) = reply(&h, &cookie, &sid, &old_rid, "once").await;
    assert_eq!((s, code(&v)), (409, "NOT_RUNNING"), "expired: {v}");

    let again = json!({"prompt": ASK, "client_request_id": "req-t13-0002"});
    assert_eq!(post(&h, &cookie, &sid, "messages", again).await.0, 201);
    let (rid, attempt) = asked(&h, &cookie, &sid).await;
    assert_ne!((&rid, &attempt), (&old_rid, &old_attempt));
    for (path, b) in [
        (
            format!("permissions/{rid}/reply"),
            json!({"decision": "once", "attempt_id": old_attempt}),
        ),
        ("cancel".to_string(), json!({"attempt_id": old_attempt})),
        (
            "cancel".to_string(),
            json!({"attempt_id": old_attempt, "client_request_id": "req-t13-0003"}),
        ),
    ] {
        let (s, v) = post(&h, &cookie, &sid, &path, b).await;
        assert_eq!((s, code(&v)), (409, "STALE_COMMAND"), "{path} {v}");
    }
    let (s, v) = reply(&h, &cookie, &sid, &old_rid, "once").await;
    assert_eq!(s, 404, "the runtime does not know the old request: {v}");
    assert_eq!(
        (log_count(&h, "reply "), log_count(&h, "interrupt ")),
        (0, interrupts)
    );
    let current = json!({"decision": "once", "attempt_id": attempt});
    let (s, v) = post(
        &h,
        &cookie,
        &sid,
        &format!("permissions/{rid}/reply"),
        current,
    )
    .await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, &sid, "completed", 40).await;
    assert_eq!((log_count(&h, "reply "), h.spawn_count()), (1, 2));
}

// ------------------------------------------------------------------ stop

/// T12: eight simultaneous stops: one interrupt at the runtime, one command, one shared result. A
/// stop after the end changes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t12_duplicate_stops_are_one_stop() {
    let (h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, "HOLD here", "req-t12-0001").await;
    until("native session", 30, || async {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        v["native_session_id"].is_string().then_some(())
    })
    .await;
    let calls = (0..8).map(|i| {
        let b = json!({"client_request_id": format!("req-t12-stop-{}", i % 2)});
        post(&h, &cookie, &sid, "cancel", b)
    });
    for (s, v) in futures_util::future::join_all(calls).await {
        assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
        assert_eq!(v["cancellation"]["stop_verified"], json!(true), "{v}");
    }
    let stops = of_type(&h, &cookie, &sid, "session.stop").await;
    assert_eq!(
        (stops.len(), &stops[0]["state"]),
        (1, &json!("COMPLETED")),
        "{stops:?}"
    );
    assert_eq!(log_count(&h, "interrupt "), 1, "{}", oc_log(&h));
    let (s, v) = post(&h, &cookie, &sid, "cancel", json!({})).await;
    assert_eq!((s, code(&v)), (409, "NOT_RUNNING"), "{v}");
    assert_eq!(of_type(&h, &cookie, &sid, "session.stop").await, stops);
}

/// T12: a stop that races the normal end. Whoever wins, the attempt and the stop command tell the
/// same story, and a completed result is never overwritten.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t12_a_stop_racing_the_normal_end_agrees_with_the_outcome() {
    let (h, cookie, wid) = server().await;
    let mut seen = std::collections::BTreeMap::<String, u32>::new();
    for n in 0..10u64 {
        let sid = create(&h, &cookie, &wid, ASK, &format!("req-t12-race-{n}")).await;
        let (rid, _) = asked(&h, &cookie, &sid).await;
        assert_eq!(reply(&h, &cookie, &sid, &rid, "once").await.0, 200);
        tokio::time::sleep(Duration::from_millis(n * 60)).await;
        let (s, v) = post(&h, &cookie, &sid, "cancel", json!({})).await;
        assert!(s == 200 || (s, code(&v)) == (409, "NOT_RUNNING"), "{s} {v}");
        let v = until("the end", 40, || async {
            let (_, v) = h
                .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
                .await;
            ["completed", "cancelled"]
                .contains(&v["status"].as_str().unwrap())
                .then_some(v)
        })
        .await;
        assert_eq!(v["status"] == "cancelled", s == 200, "{v}");
        let stops = of_type(&h, &cookie, &sid, "session.stop").await;
        if let Some(stop) = stops.first() {
            assert_eq!(stop["state"] == "COMPLETED", s == 200, "{stop}");
            assert_eq!(stop["final"], json!(true), "{stop}");
        }
        let first = of_type(&h, &cookie, &sid, "session.create").await;
        assert_eq!(first[0]["state"], json!("COMPLETED"));
        *seen
            .entry(format!("{} stops={}", v["status"], stops.len()))
            .or_default() += 1;
    }
    eprintln!("outcomes: {seen:?}");
    assert_eq!(h.spawn_count(), 10);
}

/// T12 + T16: the Control Plane dies while a stop is under way. After the restart the stop's result
/// is found; it is not carried out a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_t16_crash_during_a_stop() {
    let (mut h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, "HOLD here", "req-t12-crash").await;
    until("native session", 30, || async {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        v["native_session_id"].is_string().then_some(())
    })
    .await;
    let b = json!({"client_request_id": "req-t12-crash-stop"});
    tokio::select! {
        (s, v) = post(&h, &cookie, &sid, "cancel", b.clone()) => panic!("not expected: {s} {v}"),
        _ = until("at the runtime", 10, || async { (log_count(&h, "interrupt ") == 1).then_some(()) }) => {}
    }
    kill_server(&mut h).await;
    h.spawn_server().await;
    let (s, v) = post(&h, &cookie, &sid, "cancel", b).await;
    assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
    let stops = until("settled", 20, || async {
        let stops = of_type(&h, &cookie, &sid, "session.stop").await;
        (stops[0]["final"] == true).then_some(stops)
    })
    .await;
    assert_eq!(
        (stops.len(), &stops[0]["state"]),
        (1, &json!("COMPLETED")),
        "{stops:?}"
    );
    assert_eq!((log_count(&h, "interrupt "), h.spawn_count()), (1, 1));
}

// ------------------------------------------------------------------ isolation

/// T14: another account can neither see nor give commands, and the same request id of two accounts
/// stands for two commands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t14_commands_of_different_owners_are_separate() {
    let (h, cookie, wid) = server().await;
    let other = r2c_other_login(&h, "mallory").await;
    let sid = create(&h, &cookie, &wid, ASK, "req-t14-0001").await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let before = commands(&h, &cookie, &sid).await;
    let (s, v) = h
        .call(&other, "GET", &format!("/sessions/{sid}/commands"), None)
        .await;
    assert!(
        [403, 404].contains(&s) && v["commands"].is_null(),
        "{s} {v}"
    );
    for (s, v) in [
        reply(&h, &other, &sid, &rid, "once").await,
        post(
            &h,
            &other,
            &sid,
            "cancel",
            json!({"client_request_id": "req-t14-0001"}),
        )
        .await,
        post(
            &h,
            &other,
            &sid,
            "messages",
            json!({"prompt": TWO, "client_request_id": "req-t14-0001"}),
        )
        .await,
    ] {
        assert!([403, 404].contains(&s), "{s} {v}");
        assert!(!v.to_string().contains("payload_digest"), "{v}");
    }
    let id = before[0]["command_id"].as_str().unwrap();
    let path = format!("/executions/by-command/{id}");
    assert_eq!(h.call(&other, "GET", &path, None).await.0, 403);
    assert_eq!(commands(&h, &cookie, &sid).await, before);
    assert_eq!(
        (log_count(&h, "reply "), log_count(&h, "interrupt ")),
        (0, 0)
    );

    // The same id, other account, own workspace.
    let wid2 = h.register_workspace(&other, "other-ws").await;
    let (s, v) = h
        .call(
            &other,
            "POST",
            "/sessions",
            Some(&body(&wid2, ONE, "req-t14-0001")),
        )
        .await;
    assert_eq!(s, 201, "{v}");
    let theirs = commands(&h, &other, v["id"].as_str().unwrap()).await;
    assert_eq!(theirs[0]["owner"], json!("mallory"));
    assert_eq!(theirs[0]["workspace_id"], json!(wid2));
    assert_ne!(theirs[0]["command_id"], before[0]["command_id"]);
    assert_eq!(reply(&h, &cookie, &sid, &rid, "once").await.0, 200);
    h.wait_session(&cookie, &sid, "completed", 40).await;
}

/// The E02 execution routes use the same ledger, and are no way around the rules of a session.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t02_t03_t12_plain_executions_use_the_same_ledger() {
    let (h, cookie, wid) = server().await;
    let start = json!({"fixture_mode": "hold", "idempotency_key": "plain-0001"});
    let calls = (0..8).map(|_| h.call(&cookie, "POST", "/executions", Some(&start)));
    let answers = futures_util::future::join_all(calls).await;
    let id = answers[0].1["session_id"].as_str().unwrap().to_string();
    for (s, v) in &answers {
        assert!(
            [200, 201].contains(s) && v["session_id"] == id.as_str(),
            "{s} {v}"
        );
    }
    assert_eq!(answers.iter().filter(|a| a.0 == 201).count(), 1);
    let other = json!({"fixture_mode": "sleep", "idempotency_key": "plain-0001"});
    let (s, v) = h.call(&cookie, "POST", "/executions", Some(&other)).await;
    assert_eq!((s, code(&v)), (409, "IDEMPOTENCY_CONFLICT"), "{v}");
    let stop = json!({"idempotency_key": "plain-stop-1"});
    let path = format!("/executions/{id}/cancel");
    let calls = (0..4).map(|_| h.call(&cookie, "POST", &path, Some(&stop)));
    for (s, v) in futures_util::future::join_all(calls).await {
        assert_eq!((s, &v["ok"]), (200, &json!(true)), "{v}");
    }
    let changed = json!({"idempotency_key": "plain-stop-1", "grace_ms": 1});
    let (s, v) = h.call(&cookie, "POST", &path, Some(&changed)).await;
    assert_eq!((s, code(&v)), (409, "IDEMPOTENCY_CONFLICT"), "{v}");
    assert_eq!(h.spawn_count(), 1);

    let sid = create(&h, &cookie, &wid, ASK, "req-plain-sess").await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let own = commands(&h, &cookie, &sid).await;
    let exec = own[0]["executor_session_id"].as_str().unwrap();
    let data = json!({"kind": "permission_reply", "request_id": rid, "decision": "once"});
    for (path, b) in [
        (format!("/executions/{exec}/cancel"), json!({})),
        (
            format!("/executions/{exec}/input"),
            json!({"data": data.to_string()}),
        ),
    ] {
        let (s, v) = h.call(&cookie, "POST", &path, Some(&b)).await;
        assert_eq!((s, code(&v)), (409, "USE_SESSIONS_API"), "{v}");
    }
    assert_eq!(
        (log_count(&h, "reply "), log_count(&h, "interrupt ")),
        (0, 0)
    );
}

// ------------------------------------------------------------------ side commands left open

/// T06 + T07 + T15 for decisions and stops: the Control Plane died with one stored, one on its way,
/// and one bound to a ledger that is no longer there. After the restart none is sent by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t07_t15_open_decisions_and_stops_are_looked_up_not_sent() {
    use agent_hq_backend::command_ledger::{
        command_digest, permission_digest, CommandKind, NewCommand, Opened,
    };
    let (mut h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ASK, "req-t06-side").await;
    let (rid, attempt) = asked(&h, &cookie, &sid).await;
    let j = r2a_journal(&h).await;
    let bound = j.session_commands(&sid).await.unwrap().remove(0);
    let decision = permission_digest(&rid, "once");
    let stop = command_digest(CommandKind::SessionStop, &[&attempt]);
    let base = [
        format!("hq-{attempt}-perm-{rid}"),
        format!("hq-{attempt}-stop"),
    ];
    let new = |kind: CommandKind| {
        let permission = kind == CommandKind::SessionPermission;
        NewCommand {
            command_id: &base[usize::from(!permission)],
            kind,
            principal: "owner",
            request_id: "",
            hq_session_id: &sid,
            attempt_id: &attempt,
            workspace_id: &wid,
            target: if permission { &rid } else { "" },
            seq: 1,
            digest: if permission { &decision } else { &stop },
        }
    };
    let settled = |id: String| {
        let j = &j;
        async move {
            j.command(&id).await.unwrap().filter(|c| {
                c.updated_ms > 0
                    && (c.command_state().is_final()
                        || c.command_state() == CommandState::Uncertain)
            })
        }
    };
    let left = [
        (CommandKind::SessionPermission, "", "REJECTED", "NOT_SENT"),
        (
            CommandKind::SessionPermission,
            bound.ledger_ref.as_str(),
            "REJECTED",
            "NOT_RECEIVED",
        ),
        (
            CommandKind::SessionStop,
            "led-other/1",
            "UNCERTAIN",
            "LEDGER_NOT_COMPARABLE",
        ),
    ];
    for (kind, ledger, state, reason) in left {
        kill_server(&mut h).await;
        let Opened::New(c) = j.open_command(&new(kind), true).await.unwrap() else {
            panic!("not new");
        };
        if !ledger.is_empty() {
            assert!(j
                .command_begin(&c.command_id, &binding(&bound, ledger))
                .await
                .unwrap());
        }
        h.spawn_server().await;
        let c = until("settled", 20, || settled(c.command_id.clone())).await;
        assert_eq!(
            (c.state.as_str(), c.reason.as_str()),
            (state, reason),
            "{c:?}"
        );
    }
    assert_eq!(
        (log_count(&h, "reply "), log_count(&h, "interrupt ")),
        (0, 0)
    );
    // The user can do both again.
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, &sid, "completed", 40).await;
    assert_eq!((log_count(&h, "reply "), h.spawn_count()), (1, 1));
}

/// T06 + T07 + T15 for plain executions: a repeated request finds out what became of the first one.
/// It never dispatches it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t07_t15_open_executions_are_looked_up_not_sent() {
    let (mut h, cookie, _) = server().await;
    let j = r2a_journal(&h).await;
    let first = json!({"fixture_mode": "echo", "idempotency_key": "plain-first"});
    assert_eq!(
        h.call(&cookie, "POST", "/executions", Some(&first)).await.0,
        201
    );
    let bound = j.command("plain-first").await.unwrap().unwrap();
    for (id, ledger, status, reason) in [
        (
            "plain-lost",
            bound.ledger_ref.as_str(),
            "REJECTED",
            "NOT_RECEIVED",
        ),
        (
            "plain-other",
            "led-other/1",
            "UNCERTAIN",
            "LEDGER_NOT_COMPARABLE",
        ),
    ] {
        signal(&h.executor, libc::SIGSTOP);
        let request = json!({"fixture_mode": "echo", "idempotency_key": id});
        tokio::select! {
            (s, v) = h.call(&cookie, "POST", "/executions", Some(&request)) => panic!("not expected: {s} {v}"),
            _ = until("stored", 8, || async { j.command(id).await.unwrap() }) => {}
        }
        kill_server(&mut h).await;
        assert!(j.command_begin(id, &binding(&bound, ledger)).await.unwrap());
        signal(&h.executor, libc::SIGCONT);
        h.spawn_server().await;
        for _ in 0..2 {
            let (s, v) = h.call(&cookie, "POST", "/executions", Some(&request)).await;
            assert_eq!(s, 502, "{v}");
            assert_eq!(v["command"]["state"], json!(status), "{v}");
            assert_eq!(v["command"]["reason"], json!(reason), "{v}");
        }
    }
    assert_eq!(h.spawn_count(), 1);
}

/// T10 + T11: whether a decision was stored as sent is unknown (database timeout), so nothing was
/// sent. It does not stand in the way of the user's other decision, and is not sent later.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_t11_an_unsent_decision_does_not_block_the_other_one() {
    let (h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ASK, "req-t11-unsent").await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    r2b_sql(
        &h,
        "DEFINE EVENT slow ON command_intent WHEN $after.state = 'DISPATCHED' THEN { sleep(13s) };",
    )
    .await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "once").await;
    assert!(s >= 500, "{s} {v}");
    r2b_sql(&h, "REMOVE EVENT slow ON command_intent;").await;
    let (s, v) = reply(&h, &cookie, &sid, &rid, "reject").await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, &sid, "failed", 40).await;
    let replies: Vec<_> = oc_log(&h)
        .lines()
        .filter(|l| l.starts_with("reply "))
        .map(String::from)
        .collect();
    assert_eq!(replies, [format!("reply {rid} reject")]);
    assert!(!h.workspace_root.join(WS).join("ASKED.txt").exists());
}

/// T06 + T16: sending a command and dropping it as unsent exclude each other, whatever the timing;
/// and every earlier decision that may have been applied blocks the opposite one, not only the last.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t06_t11_t16_sent_and_unsent_exclude_each_other() {
    use agent_hq_backend::command_ledger::{permission_digest, CommandKind, NewCommand, Opened};
    let h = Harness::start().await;
    let j = r2a_journal(&h).await;
    let new = |id: &'static str, digest: &'static str| NewCommand {
        command_id: id,
        kind: CommandKind::SessionPermission,
        principal: "owner",
        request_id: "",
        hq_session_id: "ses-x",
        attempt_id: "ses-x-a1",
        workspace_id: "w",
        target: "per_1",
        seq: 1,
        digest,
    };
    let (mut sent, mut dropped) = (0, 0);
    for n in 0..30 {
        let id = format!("race-{n}");
        let c = NewCommand {
            command_id: &id,
            hq_session_id: "",
            ..new("", "d")
        };
        j.put_command(&c).await.unwrap().unwrap();
        // Even rounds hold the sender back a little, odd ones the withdrawal.
        let wait = |held: bool| Duration::from_micros(if held { n * 60 } else { 0 });
        let (b, w) = tokio::join!(
            async {
                tokio::time::sleep(wait(n % 2 == 0)).await;
                j.command_begin(&id, &json!({"ref": "l", "entries": 1}))
                    .await
            },
            async {
                tokio::time::sleep(wait(n % 2 == 1)).await;
                j.command_withdraw(&id).await
            }
        );
        let (b, w) = (b.unwrap(), w.unwrap());
        assert_ne!(b, w, "{id}");
        let want = if b {
            CommandState::Dispatched
        } else {
            CommandState::Rejected
        };
        assert_eq!(j.command(&id).await.unwrap().unwrap().command_state(), want);
        if b {
            sent += 1
        } else {
            dropped += 1
        }
        assert!(
            !j.command_withdraw(&id).await.unwrap()
                && !j
                    .command_begin(&id, &json!({"ref": "l", "entries": 1}))
                    .await
                    .unwrap()
        );
    }
    eprintln!("sent={sent} dropped={dropped}");
    assert!(sent > 0 && dropped > 0, "both orders were exercised");

    let once: &'static str = permission_digest("per_1", "once").leak();
    let reject: &'static str = permission_digest("per_1", "reject").leak();
    let Opened::New(first) = j.open_command(&new("p", once), true).await.unwrap() else {
        panic!()
    };
    assert!(j
        .command_begin(&first.command_id, &json!({"ref": "l", "entries": 1}))
        .await
        .unwrap());
    let null = Value::Null;
    for why in ["INPUT_FAILED", "STILL_PENDING"] {
        assert!(j
            .command_settle(
                &first.command_id,
                CommandState::Uncertain,
                why,
                &null,
                "",
                ""
            )
            .await
            .unwrap());
    }
    let Opened::New(second) = j.open_command(&new("p", once), true).await.unwrap() else {
        panic!()
    };
    assert!(j.command_withdraw(&second.command_id).await.unwrap());
    match j.open_command(&new("p", reject), true).await.unwrap() {
        Opened::Conflict(c) => assert_eq!(c.command_id, first.command_id),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------------ E04.06 closure

/// An Executor that is there and does not answer: every call ends within its deadline, the command
/// is uncertain (not failed), a repetition does not send it again, and its result is found once the
/// Executor answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_executor_that_does_not_answer_holds_nobody_and_nothing_is_resent() {
    let (mut h, cookie, wid) = server().await;
    h.server_env = vec![
        ("AHQ_EXECUTOR_QUERY_TIMEOUT_MS", "1000".into()),
        ("AHQ_EXECUTOR_COMMAND_TIMEOUT_MS", "3000".into()),
    ];
    h.restart_server_sigkill().await;
    let sid = create(
        &h,
        &cookie,
        &wid,
        &format!("SLOWREPLY {ASK}"),
        "req-frozen-01",
    )
    .await;
    let (rid, _) = asked(&h, &cookie, &sid).await;
    let j = r2a_journal(&h).await;
    let t0 = Instant::now();
    let ((s, v), ()) = tokio::join!(reply(&h, &cookie, &sid, &rid, "once"), async {
        until("sent", 10, || async {
            let all = j.session_commands(&sid).await.unwrap();
            let sent = |c: &CommandOut| c.target == rid && c.dispatched_ms > 0;
            all.iter().any(sent).then_some(())
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        signal(&h.executor, libc::SIGSTOP);
    });
    assert_eq!((s, code(&v)), (502, "COMMAND_UNCERTAIN"), "{v}");
    assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
    for (path, body) in [
        (
            format!("permissions/{rid}/reply"),
            json!({"decision": "once"}),
        ),
        ("cancel".into(), json!({})),
    ] {
        let t0 = Instant::now();
        let (s, v) = post(&h, &cookie, &sid, &path, body).await;
        assert!(s >= 500, "{path} {s} {v}");
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{path} {:?}",
            t0.elapsed()
        );
    }
    let (s, v) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{v}");
    assert!(!["completed", "failed", "cancelled"].contains(&v["status"].as_str().unwrap()));
    signal(&h.executor, libc::SIGCONT);
    until("the result", 40, || async {
        let all = of_type(&h, &cookie, &sid, "session.permission").await;
        (all.len() == 1 && all[0]["state"] == "COMPLETED").then_some(())
    })
    .await;
    assert_eq!((log_count(&h, "reply "), h.spawn_count()), (1, 1));
}

/// A right to read is a right to read: checked by the server for everything that commands, takes
/// over, or tells more than the execution that was shared.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_cannot_command_take_over_or_read_the_history() {
    let (h, cookie, wid) = server().await;
    let reader = r2c_other_login(&h, "reader").await;
    let sid = create(&h, &cookie, &wid, ASK, "req-reader-01").await;
    let (rid, attempt) = asked(&h, &cookie, &sid).await;
    let before = commands(&h, &cookie, &sid).await;
    let own = before[0]["executor_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let hold = json!({"fixture_mode": "hold", "idempotency_key": "reader-plain"});
    let (_, plain) = h.call(&cookie, "POST", "/executions", Some(&hold)).await;
    let plain = plain["session_id"].as_str().unwrap().to_string();
    let grant = |id: &str| json!({"session_id": id, "principal": "reader"});

    // Nobody gives this right to themselves; without a login nobody gives it at all.
    let anonymous = raw(h.port, "POST", "/admin/grant", Some(&grant(&own)), &[]).await;
    assert_eq!(anonymous.unwrap().0, 401);
    let revoke = json!({"principal": "owner"});
    let anonymous = raw(h.port, "POST", "/admin/revoke", Some(&revoke), &[]).await;
    assert_eq!(anonymous.unwrap().0, 401);
    for id in [&own, &plain] {
        let path = format!("/executions/{id}");
        let (s, v) = h
            .call(&reader, "POST", "/admin/grant", Some(&grant(id)))
            .await;
        assert_eq!(s, 403, "{v}");
        assert_eq!(h.call(&reader, "GET", &path, None).await.0, 403);
        let (s, v) = h
            .call(&cookie, "POST", "/admin/grant", Some(&grant(id)))
            .await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(h.call(&reader, "GET", &path, None).await.0, 200, "may read");
    }

    let answer = json!({"kind": "permission_reply", "request_id": rid, "decision": "once"});
    let id = before[0]["command_id"].as_str().unwrap();
    let session = |rest: &str| format!("/sessions/{sid}{rest}");
    let tries = [
        (
            "POST",
            session("/messages"),
            json!({"prompt": TWO, "client_request_id": "req-reader-02"}),
        ),
        ("POST", session("/cancel"), json!({})),
        ("POST", session("/cancel"), json!({"attempt_id": attempt})),
        (
            "POST",
            session(&format!("/permissions/{rid}/reply")),
            json!({"decision": "once"}),
        ),
        ("GET", session(""), Value::Null),
        ("GET", session("/commands"), Value::Null),
        ("GET", format!("/executions/by-command/{id}"), Value::Null),
        (
            "GET",
            "/executions/by-command/reader-plain".into(),
            Value::Null,
        ),
        (
            "POST",
            format!("/executions/{own}/input"),
            json!({"data": answer.to_string()}),
        ),
        ("POST", format!("/executions/{own}/cancel"), json!({})),
        (
            "POST",
            format!("/executions/{plain}/input"),
            json!({"data": "x"}),
        ),
        ("POST", format!("/executions/{plain}/cancel"), json!({})),
        // Taking over: the same id, passing the right on, shutting the owner out.
        ("POST", "/executions".into(), hold.clone()),
        (
            "POST",
            "/admin/grant".into(),
            json!({"session_id": plain, "principal": "third"}),
        ),
        ("POST", "/admin/revoke".into(), revoke.clone()),
    ];
    for (method, path, body) in tries {
        let body = Some(&body).filter(|b| !b.is_null());
        let (s, v) = h.call(&reader, method, &path, body).await;
        assert!([403, 404].contains(&s), "{method} {path}: {s} {v}");
        let text = v.to_string();
        assert!(
            !text.contains("payload_digest") && !text.contains("ASKED"),
            "{path} {v}"
        );
    }
    let (_, list) = h.call(&reader, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"], json!([]));

    // Nothing happened, and the owner still can.
    assert_eq!(commands(&h, &cookie, &sid).await, before);
    assert_eq!(
        (
            log_count(&h, "reply "),
            log_count(&h, "interrupt "),
            h.spawn_count()
        ),
        (0, 0, 2)
    );
    assert_eq!(reply(&h, &cookie, &sid, &rid, "once").await.0, 200);
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let path = format!("/executions/{plain}/cancel");
    assert_eq!(
        h.call(&cookie, "POST", &path, Some(&json!({}))).await.0,
        200
    );
}

/// Terminal input may be a password: neither it nor anything it could be guessed from is written to
/// either ledger. An id still stands for one input.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn terminal_input_leaves_nothing_to_guess_from() {
    use sha2::{Digest, Sha256};
    const SECRET: &str = "4711";
    let (mut h, cookie, _) = server().await;
    let start = json!({"fixture_mode": "hold", "idempotency_key": "input-exec"});
    let (_, v) = h.call(&cookie, "POST", "/executions", Some(&start)).await;
    let id = v["session_id"].as_str().unwrap().to_string();
    let path = format!("/executions/{id}/input");
    let input = |data: &str| json!({"data": data, "idempotency_key": "input-0001"});
    let (s, v) = h.call(&cookie, "POST", &path, Some(&input(SECRET))).await;
    assert_eq!((s, &v["ok"]), (200, &json!(true)), "{v}");
    let (s, v) = h.call(&cookie, "POST", &path, Some(&input(SECRET))).await;
    assert_eq!((s, &v["replayed"]), (200, &json!(true)), "{v}");
    let (s, v) = h.call(&cookie, "POST", &path, Some(&input("4712"))).await;
    assert_eq!((s, code(&v)), (409, "IDEMPOTENCY_CONFLICT"), "{v}");

    let command = format!("execution.input:{id}:input-0001");
    let c = r2a_journal(&h)
        .await
        .command(&command)
        .await
        .unwrap()
        .unwrap();
    let ledger = std::fs::read_to_string(h.state_dir.join("ledger.jsonl")).unwrap();
    let lines: Vec<_> = ledger.lines().filter(|l| l.contains(&command)).collect();
    assert!(!lines.is_empty());
    let payload = json!({"data": SECRET});
    let candidates = [
        SECRET.to_string(),
        payload.to_string(),
        json!([id, payload.to_string()]).to_string(),
        json!([id, SECRET]).to_string(),
        json!(["execution.input", [id, payload.to_string()]]).to_string(),
        json!(["InputRequest", id, payload]).to_string(),
    ];
    for text in candidates {
        let sha = format!("{:x}", Sha256::digest(text.as_bytes()));
        let fnv = agent_hq_backend::ledger::payload_hash(&text);
        for found in [sha, fnv] {
            assert!(!c.payload_hash.contains(&found), "{text}");
            assert!(!lines.iter().any(|l| l.contains(&found)), "{text}");
        }
    }
    assert!(!format!("{c:?}").contains(&format!("\"{SECRET}\"")));

    // After a restart it cannot be compared: refused, and not written again.
    h.restart_server_sigkill().await;
    let (s, v) = h.call(&cookie, "POST", &path, Some(&input(SECRET))).await;
    assert_eq!((s, code(&v)), (409, "INPUT_NOT_COMPARABLE"), "{v}");
    assert_eq!(v["command"]["state"], json!("COMPLETED"), "{v}");
    let again = std::fs::read_to_string(h.state_dir.join("ledger.jsonl")).unwrap();
    assert_eq!(
        again.lines().filter(|l| l.contains(&command)).count(),
        lines.len()
    );
}

async fn with_token(port: u16, token: &str, path: &str, body: &Value) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = body.to_string();
    let mut c = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nauthorization: Bearer {token}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    c.write_all((head + &body).as_bytes()).await.unwrap();
    let mut answer = String::new();
    c.read_to_string(&mut answer).await.unwrap();
    answer
}

/// N7 + N8: the plain execution route is no way around the rules of a session, for no caller, and
/// ids of the shape the Control Plane gives out cannot be taken by a client.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plain_executions_start_no_native_work_and_take_no_reserved_id() {
    let (mut h, cookie, _) = server().await;
    h.server_env = vec![("AHQ_TOKENS", "alice:token-a".into())];
    h.restart_server_sigkill().await;
    let native = [
        json!({"fixture_mode": "opencode", "prompt": ONE}),
        json!({"fixture_mode": "echo", "native_session_id": "ses_x"}),
        json!({"fixture_mode": "echo", "workdir": "e03-ws"}),
        json!({"fixture_mode": "echo", "model": "m"}),
    ];
    for (n, mut request) in native.into_iter().enumerate() {
        request["idempotency_key"] = json!(format!("native-{n}"));
        let (s, v) = h.call(&cookie, "POST", "/executions", Some(&request)).await;
        assert_eq!((s, code(&v)), (403, "USE_SESSIONS_API"), "{v}");
        let answer = with_token(h.port, "token-a", "/executions", &request).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "token caller: {answer}");
    }
    for id in ["hq-ses-1-a2", "session.stop:ses-1:x"] {
        let request = json!({"fixture_mode": "echo", "idempotency_key": id});
        let (s, v) = h.call(&cookie, "POST", "/executions", Some(&request)).await;
        assert_eq!((s, code(&v)), (400, "INVALID_REQUEST_ID"), "{v}");
    }
    assert_eq!(h.spawn_count(), 0);
}

/// N3: an instruction that was carried out is reported as such, also when its workspace is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repeated_instruction_is_answered_before_the_workspace_is_looked_at() {
    let (h, cookie, wid) = server().await;
    let sid = create(&h, &cookie, &wid, ONE, "req-gone-0001").await;
    h.wait_session(&cookie, &sid, "completed", 40).await;
    let next = json!({"prompt": ONE, "client_request_id": "req-gone-0002"});
    assert_eq!(
        post(&h, &cookie, &sid, "messages", next.clone()).await.0,
        201
    );
    h.wait_session(&cookie, &sid, "completed", 40).await;
    r2b_sql(&h, "DELETE workspace;").await;
    let (s, v) = post(&h, &cookie, &sid, "messages", next).await;
    assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    let new = json!({"prompt": ONE, "client_request_id": "req-gone-0003"});
    let (s, v) = post(&h, &cookie, &sid, "messages", new).await;
    assert_eq!((s, code(&v)), (409, "WORKSPACE_GONE"), "{v}");
    assert_eq!(h.spawn_count(), 2);
}

/// N9: a stop given before is looked up, also while no Executor can be reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repeated_stop_is_answered_without_an_executor() {
    let (mut h, cookie, _) = server().await;
    let start = json!({"fixture_mode": "hold", "idempotency_key": "stop-exec"});
    let (_, v) = h.call(&cookie, "POST", "/executions", Some(&start)).await;
    let path = format!("/executions/{}/cancel", v["session_id"].as_str().unwrap());
    let stop = json!({"idempotency_key": "stop-0001", "grace_ms": 200});
    let (s, v) = h.call(&cookie, "POST", &path, Some(&stop)).await;
    assert_eq!(s, 200, "{v}");
    if let Some(mut c) = h.executor.take() {
        let _ = c.kill().await;
    }
    let (s, v) = h.call(&cookie, "POST", &path, Some(&stop)).await;
    assert_eq!((s, &v["replayed"]), (200, &json!(true)), "{v}");
}
