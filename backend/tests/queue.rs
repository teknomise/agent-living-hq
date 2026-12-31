//! AHQ-E04.03 + E04.04: the queue and the workspace reservation, with real processes (SurrealDB,
//! Executor, Control Plane) and a fake runtime. T-numbers are those of the work order.
//!
//! T20 is `t08_…` in `commands.rs`; what everybody sees at once is in `registry.rs` (`e0404_…`,
//! `e0405_…`); T22 is every other suite.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use agent_hq_backend::queue_store::{Admitted, QueueOut, WriterOut};
use agent_hq_backend::session_state::{AttemptPhase, EvidenceSource, TerminalEvidence};
use agent_hq_backend::session_store::Reservation;
use agent_hq_backend::workspace::Place;
use std::sync::Arc;

/// Several harmless fake runtimes at once, so that only workspaces keep them apart. Never in use.
const MANY: (&str, &str) = ("AHQ_UNSAFE_CONCURRENT_NATIVE", "1");
const TWO: &str = "Create TWO.txt containing exactly TWO_OK.";
const SLOT: &str = "EXECUTION_SLOT_EXHAUSTED";

impl Lab {
    async fn begin(&self, wid: &str, prompt: &str, crid: &str) -> (u16, String) {
        let (s, v) = self.try_create(wid, prompt, crid).await;
        assert!([201, 202].contains(&s), "{v}");
        (s, v["id"].as_str().unwrap().to_string())
    }

    async fn cancel(&self, sid: &str) -> Value {
        let (s, v) = self.post(sid, "cancel", json!({})).await;
        assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
        v
    }

    async fn entry(&self, sid: &str) -> QueueOut {
        let j = r2a_journal(&self.h).await;
        j.session_queue(sid).await.unwrap().pop().unwrap()
    }

    async fn writer(&self, attempt_id: &str) -> Option<WriterOut> {
        let j = r2a_journal(&self.h).await;
        j.writer_of(attempt_id).await.unwrap()
    }

    /// Who holds which place now. No two of them overlap, ever.
    async fn holders(&self) -> Vec<String> {
        let all = r2a_journal(&self.h).await.held_writers().await.unwrap();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(!a.place().overlaps(&b.place()), "{a:?} {b:?}");
            }
        }
        let mut ids: Vec<String> = all.into_iter().map(|w| w.hq_session_id).collect();
        ids.sort_unstable();
        ids
    }

    fn sent_to(&self, ws: &str, text: &str) -> usize {
        let log = oc_log_of(&self.h, ws);
        let mine = |l: &&str| l.starts_with("prompt ") && l.ends_with(text);
        log.lines().filter(mine).count()
    }
}

/// T01 + T02 + T21: three sessions, one slot. One runs, two wait in order, with nothing on the host.
/// Whoever is first goes by itself when the slot is free, with the work as it was given.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t02_t21_one_slot_and_a_line() {
    let lab = lab().await;
    let (wb, wc) = (lab.workspace("ws-b").await, lab.workspace("ws-c").await);
    let a = lab.create(HOLD, "req-q01-0001").await;
    lab.running(&a).await;
    let work = json!({
        "workspace_id": wb, "prompt": "HOLD b", "client_request_id": "req-q01-0002",
        "task": {"scope": "only b", "acceptance": "it holds"},
    });
    let answer = lab
        .h
        .call(&lab.cookie, "POST", "/sessions", Some(&work))
        .await;
    assert_eq!(answer.0, 202);
    let b = waits(&answer, &[SLOT]);
    let answer = lab.try_create(&wc, ONE, "req-q01-0003").await;
    let c = waits(&answer, &[SLOT]);
    for (sid, position) in [(&b, 1), (&c, 2)] {
        let v = lab.get(sid).await;
        assert_eq!(v["queue"]["position"], position, "{v}");
        assert_eq!(v["queue"]["state"], "WAITING");
        assert_eq!(v["workspace_reservation"], Value::Null);
        assert_eq!(v["attempts"][0]["phase"], "QUEUED");
        assert_eq!(v["attempts"][0]["spawn_count"], 0);
        let l = &v["lifecycle"];
        assert_eq!(
            (&l["runtime_state"], &l["runtime_liveness"]),
            (&json!("queued"), &json!("not_started"))
        );
        assert_eq!(l["actions"]["cancel_queue"]["available"], true);
        assert_eq!(l["actions"]["stop"]["available"], false);
    }
    let (_, list) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
    let of = |sid: &str| {
        let all = list["sessions"].as_array().unwrap();
        all.iter().find(|s| s["id"] == sid).unwrap()["queue"].clone()
    };
    assert_eq!(
        (&of(&a), &of(&b)["position"], &of(&c)["reason"]),
        (&Value::Null, &json!(1), &json!(SLOT))
    );
    assert_eq!(lab.h.spawn_count(), 1);
    let kept = lab.get(&b).await;
    let context = kept["work_context"].clone();
    assert_eq!(
        (
            &context["objective"],
            &context["scope"],
            &context["acceptance"]
        ),
        (&json!("HOLD b"), &json!("only b"), &json!("it holds"))
    );
    let e = lab.entry(&b).await;
    assert_eq!(
        (e.workspace_id.as_str(), e.principal.as_str(), e.priority),
        (wb.as_str(), "owner", 0)
    );
    assert_eq!(e.profile_principal, "owner");
    assert_eq!(e.command_id, format!("hq-{b}-a1"));
    assert!(e.need_pids > 0 && e.need_memory_bytes > 0, "{e:?}");

    lab.cancel(&a).await;
    let v = lab.running(&b).await;
    assert_eq!(v["work_context"], context);
    assert_eq!(v["queue"]["state"], "DISPATCHED");
    assert_eq!(v["workspace_reservation"]["state"], "held");
    assert_eq!(lab.get(&c).await["queue"]["position"], 1);
    assert_eq!((lab.h.spawn_count(), lab.sent_to("ws-b", "HOLD b")), (2, 1));
    lab.cancel(&b).await;
    let v = lab.completed(&c).await;
    assert_eq!(v["workspace_reservation"]["state"], "released", "{v}");
    assert_eq!((lab.h.spawn_count(), lab.sent_to("ws-c", ONE)), (3, 1));
    assert!(lab.holders().await.is_empty());
}

/// T03 + T05 + T18: the Control Plane dies with one execution running, two instructions waiting and
/// one cancelled. The next one goes on: same order, nothing sent again, nothing cancelled comes back,
/// and not everything at once. A repetition of a request adds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_t05_t18_the_queue_outlives_the_control_plane() {
    let mut lab = lab().await;
    let mut wids = Vec::new();
    for ws in ["ws-b", "ws-c", "ws-d"] {
        wids.push(lab.workspace(ws).await);
    }
    let a = lab.create(HOLD, "req-q03-0000").await;
    let running = lab.running(&a).await["attempts"][0]["executor_session_id"].clone();
    let mut sids = Vec::new();
    for (i, w) in wids.iter().enumerate() {
        let id = format!("req-q03-000{}", i + 1);
        sids.push(waits(
            &lab.try_create(w, ["HOLD b", "HOLD c", ONE][i], &id).await,
            &[SLOT],
        ));
    }
    lab.cancel(&sids[1]).await;
    let line = || async {
        let j = r2a_journal(&lab.h).await;
        let all = j.waiting().await.unwrap();
        all.into_iter()
            .map(|e| (e.hq_session_id, e.seq, e.enqueued_ms))
            .collect::<Vec<_>>()
    };
    let before = line().await;
    assert_eq!(before.len(), 2);
    lab.h.restart_server_sigkill().await;
    lab.link("responsive").await;
    let same = || async {
        let j = r2a_journal(&lab.h).await;
        let all = j.waiting().await.unwrap();
        all.into_iter()
            .map(|e| (e.hq_session_id, e.seq, e.enqueued_ms))
            .collect::<Vec<_>>()
    };
    assert_eq!(same().await, before);
    for _ in 0..3 {
        let (s, v) = lab.try_create(&wids[0], "HOLD b", "req-q03-0001").await;
        assert_eq!((s, &v["id"]), (200, &json!(sids[0])), "{v}");
        assert_eq!(v["queue"]["position"], 1);
    }
    assert_eq!(count_rows(&lab.h, "work_queue").await, 4);
    let v = lab.running(&a).await;
    assert_eq!(v["attempts"][0]["executor_session_id"], running);
    assert_eq!(lab.h.spawn_count(), 1);

    lab.cancel(&a).await;
    lab.running(&sids[0]).await;
    assert_eq!(lab.get(&sids[2]).await["status"], "queued", "one at a time");
    lab.cancel(&sids[0]).await;
    lab.completed(&sids[2]).await;
    assert_eq!(lab.get(&sids[1]).await["status"], "cancelled");
    let sent = [("ws-b", "HOLD b"), ("ws-c", "HOLD c"), ("ws-d", ONE)];
    assert_eq!(sent.map(|(w, t)| lab.sent_to(w, t)), [1, 0, 1]);
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T18: a Control Plane that dies after it let an instruction go and before it sent it. The next one
/// puts it back, and it is sent once, under a new reservation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t18_let_go_and_never_sent() {
    let mut lab = lab().await;
    lab.kill_executor().await;
    let a = lab.try_create(&lab.wid, ONE, "req-q18-0001").await;
    let sid = waits(&a, &["EXECUTOR_UNAVAILABLE"]);
    let mut server = lab.h.server.take().unwrap();
    let _ = server.kill().await;
    let j = r2a_journal(&lab.h).await;
    let aid = format!("{sid}-a1");
    let place = Place::of(&lab.h.workspace_root.join("e03-ws")).unwrap();
    let share = Reservation {
        policy_revision: "rp-gone".into(),
        ..Default::default()
    };
    let got = j
        .admit_queued(&aid, &place, &|_, _| Ok(share.clone()))
        .await;
    assert_eq!(got.unwrap(), Admitted::Yes);
    let first = lab.writer(&aid).await.unwrap();
    assert_eq!(first.state, "HELD");
    lab.h.spawn_server().await;
    lab.waits_for(&sid, &["EXECUTOR_UNAVAILABLE"]).await;
    assert_eq!(lab.writer(&aid).await.unwrap().state, "RELEASED");
    // Put back, it cannot be sent, whoever still believes to be about to.
    let ledger = json!({"ref": "led-x", "entries": 1, "head": "h"});
    let command = format!("hq-{aid}");
    assert!(!j.command_begin(&command, &ledger).await.unwrap());
    lab.h.spawn_executor().await;
    lab.completed(&sid).await;
    let now = lab.writer(&aid).await.unwrap();
    assert!(now.generation > first.generation, "{now:?}");
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
}

/// T04: cancelled while it waits. Nothing was started, nothing is held, the same stop asked for again
/// has the same answer, and the others move up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_cancelled_in_the_queue_never_starts() {
    let lab = lab().await;
    let other = lab.workspace("other-ws").await;
    let a = lab.create(HOLD, "req-q04-0001").await;
    lab.running(&a).await;
    let b = waits(&lab.try_create(&other, TWO, "req-q04-0002").await, &[SLOT]);
    let c = waits(
        &lab.try_create(&other, ONE, "req-q04-0003").await,
        &["WORKSPACE_QUEUED"],
    );
    let stop = json!({"client_request_id": "req-q04-stop", "attempt_id": format!("{b}-a1")});
    for again in [false, true] {
        let (s, v) = lab.post(&b, "cancel", stop.clone()).await;
        assert_eq!((s, &v["status"]), (200, &json!("cancelled")), "{v}");
        assert_eq!(v["cancellation"]["stop_verified"], true);
        assert_eq!(v["replayed"], if again { json!(true) } else { Value::Null });
        assert_eq!(v["queue"]["state"], "CANCELLED");
        assert_eq!(v["lifecycle"]["runtime_state"], "not_started");
        assert_eq!(v["identity"]["new_execution_blocked"], false);
    }
    let (s, v) = lab.say(&b, ONE, "req-q04-stop").await;
    assert_eq!((s, code(&v)), (409, "REQUEST_ID_REUSED"), "{v}");
    let (s, v) = lab.post(&b, "cancel", json!({})).await;
    assert_eq!((s, code(&v)), (409, "NOT_RUNNING"), "{v}");
    let e = lab.entry(&b).await;
    assert_eq!(
        (e.state.as_str(), e.cancelled_by.as_str()),
        ("CANCELLED", "owner")
    );
    let (_, v) = lab
        .h
        .call(&lab.cookie, "GET", &format!("/sessions/{b}/commands"), None)
        .await;
    let command = &v["commands"][0];
    assert_eq!(
        (
            &command["state"],
            &command["reason"],
            &command["send_count"]
        ),
        (&json!("REJECTED"), &json!("CANCELLED_IN_QUEUE"), &json!(0))
    );
    lab.waits_for(&c, &[SLOT]).await;
    assert_eq!(lab.get(&c).await["queue"]["position"], 1);
    lab.cancel(&a).await;
    lab.completed(&c).await;
    assert_eq!((lab.h.spawn_count(), lab.sent_to("other-ws", TWO)), (2, 0));
}

/// T17, without chance: the cancel is complete between the look of the scheduler and its write. The
/// scheduler finds that out, and nothing is let go. The other way round the cancel finds nothing to
/// cancel, and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_cancel_and_letting_go_exclude_each_other() {
    let mut lab = lab().await;
    lab.kill_executor().await;
    let mut sids = Vec::new();
    for id in ["req-q17-0001", "req-q17-0002"] {
        sids.push(lab.begin(&lab.wid, ONE, id).await.1);
    }
    let mut server = lab.h.server.take().unwrap();
    let _ = server.kill().await;
    let place = Place::of(&lab.h.workspace_root.join("e03-ws")).unwrap();
    let j = Arc::new(r2a_journal(&lab.h).await);
    let looked = Arc::new(std::sync::Barrier::new(2));
    let cancelled = Arc::new(std::sync::Barrier::new(2));
    let rt = tokio::runtime::Handle::current();
    let first = format!("{}-a1", sids[0]);
    let scheduler = {
        let (j, looked, cancelled) = (j.clone(), looked.clone(), cancelled.clone());
        let (rt, place, aid) = (rt.clone(), place.clone(), first.clone());
        tokio::task::spawn_blocking(move || {
            let first = std::sync::atomic::AtomicBool::new(true);
            let decide = |_: &[_], _: &[WriterOut]| {
                if first.swap(false, Ordering::SeqCst) {
                    looked.wait();
                    cancelled.wait();
                }
                Ok(Reservation::default())
            };
            rt.block_on(j.admit_queued(&aid, &place, &decide)).unwrap()
        })
    };
    let user = {
        let (j, aid) = (j.clone(), first.clone());
        tokio::task::spawn_blocking(move || {
            looked.wait();
            let done = rt.block_on(j.cancel_queued(&aid, "owner", "")).unwrap();
            cancelled.wait();
            done
        })
    };
    assert!(user.await.unwrap());
    assert_eq!(scheduler.await.unwrap(), Admitted::Gone);
    let a = j.get_attempt(&first).await.unwrap().unwrap();
    assert_eq!(
        (a.phase.as_str(), a.res_policy_rev.as_str()),
        ("CANCELLED", "")
    );
    assert!(j.held_writers().await.unwrap().is_empty());

    let second = format!("{}-a1", sids[1]);
    let yes = |_: &[_], _: &[WriterOut]| Ok(Reservation::default());
    let got = j.admit_queued(&second, &place, &yes).await.unwrap();
    assert_eq!(got, Admitted::Yes);
    assert!(!j.cancel_queued(&second, "owner", "").await.unwrap());
    let a = j.get_attempt(&second).await.unwrap().unwrap();
    assert_eq!(a.phase, "REQUESTED");
    assert_eq!(j.held_writers().await.unwrap().len(), 1);
}

/// T17 over HTTP: the slot becomes free at the moment the next one is cancelled. Either it never
/// started, or it was started and stopped; both are said truthfully and leave nothing behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_cancel_at_the_moment_of_its_turn() {
    let lab = lab().await;
    let other = lab.workspace("other-ws").await;
    for n in 0..4u64 {
        let a = lab.create(HOLD, &format!("req-q17-a{n:03}")).await;
        lab.running(&a).await;
        let text = format!("HOLD round {n}");
        let b = lab
            .begin(&other, &text, &format!("req-q17-b{n:03}"))
            .await
            .1;
        let ((), v) = tokio::join!(
            async {
                lab.cancel(&a).await;
            },
            async {
                tokio::time::sleep(Duration::from_millis(60 * n)).await;
                lab.cancel(&b).await
            }
        );
        assert_eq!(v["cancellation"]["stop_verified"], true, "{v}");
        let started = v["queue"]["state"] == "DISPATCHED";
        assert_eq!(
            v["attempts"][0]["executor_session_id"].is_string(),
            started,
            "{v}"
        );
        assert!(lab.sent_to("other-ws", &text) <= usize::from(started));
        assert!(lab.holders().await.is_empty());
    }
}

/// T06 + T07 + T09 + T10: room for many, one workspace under two names: its own, and a link that
/// another user registered under an id of its own. Only one of them runs. Work elsewhere passes them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t07_t09_t10_one_writer_per_workspace() {
    let lab = lab_with(&[MANY]).await;
    let root = &lab.h.workspace_root;
    std::os::unix::fs::symlink(root.join("e03-ws"), root.join("alias")).unwrap();
    let body = json!({"name": "alias"});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/workspaces", Some(&body))
        .await;
    assert_eq!((s, code(&v)), (409, "WORKSPACE_EXISTS"), "{v}");
    let mallory = r2c_other_login(&lab.h, "mallory").await;
    let theirs = lab.h.register_workspace(&mallory, "alias").await;
    assert_ne!(theirs, lab.wid);
    let elsewhere = lab.workspace("other-ws").await;

    let a = lab.create(HOLD, "req-q06-0001").await;
    lab.running(&a).await;
    let b = waits(
        &lab.try_create(&lab.wid, "HOLD b", "req-q06-0002").await,
        &["WORKSPACE_BUSY"],
    );
    let body = json!({"workspace_id": theirs, "prompt": ONE, "client_request_id": "req-q06-0003"});
    let answer = lab.h.call(&mallory, "POST", "/sessions", Some(&body)).await;
    let c = waits(&answer, &["WORKSPACE_QUEUED"]);
    assert!(
        !answer.1.to_string().contains(&a),
        "names a session of others"
    );
    let (s, d) = lab.begin(&elsewhere, HOLD, "req-q06-0004").await;
    assert_eq!(s, 201, "work elsewhere does not wait");
    lab.running(&d).await;
    let mut two = vec![a.clone(), d.clone()];
    two.sort_unstable();
    assert_eq!(lab.holders().await, two);
    assert_eq!(lab.h.spawn_count(), 2);

    lab.cancel(&a).await;
    lab.running(&b).await;
    let mut two = vec![b.clone(), d.clone()];
    two.sort_unstable();
    assert_eq!(lab.holders().await, two);
    let (_, v) = lab
        .h
        .call(&mallory, "GET", &format!("/sessions/{c}"), None)
        .await;
    assert_eq!(v["status"], "queued", "{v}");
    lab.cancel(&b).await;
    lab.h.wait_session(&mallory, &c, "completed", 30).await;
    assert_eq!(lab.h.spawn_count(), 4);
}

/// T08: a directory inside one that is taken. Within one root that cannot be registered; another root
/// makes it possible.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_a_directory_inside_a_taken_one_is_taken() {
    let mut lab = lab_with(&[MANY]).await;
    let outer = lab.h.workspace_root.join("e03-ws");
    std::fs::create_dir_all(outer.join("inner")).unwrap();
    let a = lab.create(HOLD, "req-q08-0001").await;
    lab.running(&a).await;
    let mut server = lab.h.server.take().unwrap();
    let _ = server.kill().await;
    let root = outer.to_str().unwrap().to_string();
    lab.h.server_env.push(("AHQ_WORKSPACE_ROOT", root));
    lab.h.spawn_server().await;
    lab.link("responsive").await;
    let inner = lab.h.register_workspace(&lab.cookie, "inner").await;
    waits(
        &lab.try_create(&inner, ONE, "req-q08-0002").await,
        &["WORKSPACE_BUSY"],
    );
    assert_eq!(lab.holders().await, [a]);
    assert_eq!(lab.h.spawn_count(), 1);
}

/// T11: the workspace cannot be written down. Then the share of the host is not given either; when it
/// can, both are there. And an instruction the Executor could not start gives both back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_both_reservations_or_none() {
    let mut lab = lab().await;
    r2b_sql(
        &lab.h,
        "DEFINE EVENT broken ON workspace_writer WHEN $event = 'CREATE' THEN { THROW 'broken'; };",
    )
    .await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-q11-0001").await;
    assert_eq!((s, &v["status"]), (202, &json!("queued")), "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let j = r2a_journal(&lab.h).await;
    let a = j.list_attempts(&sid).await.unwrap().remove(0);
    assert_eq!(
        (a.phase.as_str(), a.res_pids, a.res_policy_rev.as_str()),
        ("QUEUED", 0, "")
    );
    assert_eq!(lab.entry(&sid).await.state, "WAITING");
    assert!(j.list_open_attempts().await.unwrap().is_empty());
    assert_eq!((lab.holders().await.len(), lab.h.spawn_count()), (0, 0));
    r2b_sql(&lab.h, "REMOVE EVENT broken ON workspace_writer;").await;
    lab.completed(&sid).await;
    assert_eq!(lab.h.spawn_count(), 1);

    lab.kill_executor().await;
    lab.h.executor_env = vec![("POC03_OPENCODE_BIN", "/nowhere/opencode".into())];
    lab.h.spawn_executor().await;
    lab.link("responsive").await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-q11-0002").await;
    assert!(s >= 400, "{s} {v}");
    let open = j.list_open_attempts().await.unwrap();
    assert!(open.is_empty(), "{open:?}");
    assert!(lab.holders().await.is_empty());
    let sessions = j.list_agent_sessions("owner").await.unwrap();
    assert_eq!(sessions[0].status, "failed", "{sessions:?}");
}

/// T12 + T13 + T15: the Executor dies and its successor cannot tell how the execution ended. Neither
/// that, nor a restart of the Control Plane, nor any lapse of time opens the workspace, although the
/// host itself has room again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_t13_t15_no_proof_no_workspace() {
    let mut lab = lab().await;
    let other = lab.workspace("other-ws").await;
    let a = lab.create("HOLD TOOL DETACH", "req-q12-0001").await;
    lab.running(&a).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let b = lab.begin(&lab.wid, ONE, "req-q12-0002").await.1;
    lab.kill_executor().await;
    lab.link("disconnected").await;
    lab.waits_for(&b, &["WORKSPACE_BUSY", "EXECUTOR_UNAVAILABLE"])
        .await;
    assert_eq!(lab.holders().await, std::slice::from_ref(&a));
    kill(tool);
    gone(tool).await;
    lab.h.spawn_executor().await;
    lab.waits_for(&b, &["WORKSPACE_UNRESOLVED"]).await;
    // Whoever takes age for proof would open it now.
    r2b_sql(
        &lab.h,
        "UPDATE workspace_writer SET acquired_ms = 1; UPDATE session_active_attempt SET claimed_ms = 1; \
         UPDATE execution_attempt SET started_ms = 1 WHERE phase = 'UNKNOWN'; \
         UPDATE agent_session SET last_observed_ms = 1;",
    )
    .await;
    lab.h.restart_server_sigkill().await;
    lab.link("responsive").await;
    let c = lab.begin(&other, ONE, "req-q12-0003").await.1;
    lab.completed(&c).await;
    lab.waits_for(&b, &["WORKSPACE_UNRESOLVED"]).await;
    assert_eq!(lab.holders().await, std::slice::from_ref(&a));
    let v = lab.get(&a).await;
    assert_eq!(v["workspace_reservation"]["state"], "held", "{v}");
    assert_eq!((lab.h.spawn_count(), lab.sent_to("e03-ws", ONE)), (2, 0));
}

/// T14: a stop that is not proven keeps the workspace. When it is proven the next one goes in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t14_an_unproven_stop_keeps_the_workspace() {
    let lab = lab_with(&[MANY]).await;
    let a = lab.create("HOLD DAEMON", "req-q14-0001").await;
    lab.running(&a).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let b = waits(
        &lab.try_create(&lab.wid, ONE, "req-q14-0002").await,
        &["WORKSPACE_BUSY"],
    );
    let (s, v) = lab.post(&a, "cancel", json!({})).await;
    assert_eq!(
        (s, &v["cancellation"]["stop_verified"]),
        (200, &json!(false)),
        "{v}"
    );
    lab.waits_for(&b, &["WORKSPACE_UNRESOLVED"]).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(lab.holders().await, std::slice::from_ref(&a));
    assert_eq!(lab.h.spawn_count(), 1);
    kill(tool);
    gone(tool).await;
    lab.cancel(&a).await;
    lab.completed(&b).await;
    assert_eq!(lab.h.spawn_count(), 2);
}

/// T16: a report about an attempt that has ended, repeated while a newer one holds the workspace, and
/// one that never held it. Neither releases what the newer one holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t16_an_older_owner_releases_nothing() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-q16-0001").await;
    lab.completed(&sid).await;
    let (s, v) = lab.say(&sid, HOLD, "req-q16-0002").await;
    assert_eq!(s, 201, "{v}");
    lab.running(&sid).await;
    let (one, two) = (format!("{sid}-a1"), format!("{sid}-a2"));
    let old = lab.writer(&one).await.unwrap();
    let new = lab.writer(&two).await.unwrap();
    assert_eq!(
        (old.state.as_str(), new.state.as_str()),
        ("RELEASED", "HELD")
    );
    assert!(new.generation > old.generation);
    assert!(!new.executor_instance_id.is_empty() && new.acquired_ms >= old.released_ms);
    let j = r2a_journal(&lab.h).await;
    let a = j.get_attempt(&one).await.unwrap().unwrap();
    let report: Value = serde_json::from_str(&a.report_json).unwrap();
    let ev = TerminalEvidence {
        source: EvidenceSource::ExecutorExit,
        command_id: a.command_id.clone(),
        executor_session_id: a.executor_session_id.clone(),
        executor_instance_id: a.executor_instance_id.clone(),
        reason: "late".into(),
        exit: Some(json!({"success": true})),
        report: Some(report),
    };
    for (id, to) in [
        (&one, AttemptPhase::Completed),
        (&one, AttemptPhase::Failed),
        (&two, AttemptPhase::Completed),
    ] {
        let _ = j
            .attempt_update(id, to, "", 0, "", false, "", "", Some(&ev))
            .await;
        let now = lab.writer(&two).await.unwrap();
        assert_eq!(
            (now.state.as_str(), now.generation),
            ("HELD", new.generation)
        );
    }
    assert_eq!(lab.holders().await, [sid]);
}

/// T19: who may look or stop is decided as everywhere: another user, nobody, and a page without the
/// CSRF header change nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t19_only_the_owner_cancels() {
    let lab = lab().await;
    let other = lab.workspace("other-ws").await;
    let a = lab.create(HOLD, "req-q19-0001").await;
    lab.running(&a).await;
    let b = waits(&lab.try_create(&other, ONE, "req-q19-0002").await, &[SLOT]);
    let mallory = r2c_other_login(&lab.h, "mallory").await;
    let path = format!("/sessions/{b}/cancel");
    let (s, v) = lab.h.call(&mallory, "POST", &path, Some(&json!({}))).await;
    assert_eq!((s, code(&v)), (403, "FORBIDDEN"), "{v}");
    let (s, _, body) = raw(lab.h.port, "POST", &path, Some(&json!({})), &[])
        .await
        .unwrap();
    assert_eq!(s, 401, "{body}");
    let cookie = [("cookie".to_string(), format!("ahq_session={}", lab.cookie))];
    let (s, _, body) = raw(lab.h.port, "POST", &path, Some(&json!({})), &cookie)
        .await
        .unwrap();
    assert_eq!(s, 403, "{body}");
    let (_, list) = lab.h.call(&mallory, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"], json!([]));
    let e = lab.entry(&b).await;
    assert_eq!((e.state.as_str(), e.cancelled_by.as_str()), ("WAITING", ""));
}

/// The operator holds the queue: work is taken in and nothing is let go, until that is over. What is
/// refused for its content is refused as always, and only instructions wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paused_queue_takes_in_and_lets_nothing_go() {
    let mut lab = lab().await;
    lab.h.server_env.push(("AHQ_QUEUE_PAUSED", "1".into()));
    lab.h.restart_server_sigkill().await;
    lab.link("responsive").await;
    let a = lab.try_create(&lab.wid, ONE, "req-qpa-0001").await;
    let sid = waits(&a, &["MAINTENANCE"]);
    for (wid, prompt, want) in [("nowhere", ONE, 404), (lab.wid.as_str(), " ", 400)] {
        let (s, v) = lab.try_create(wid, prompt, "req-qpa-0002").await;
        assert_eq!(s, want, "{v}");
    }
    let (s, v) = lab.say(&sid, ONE, "req-qpa-0003").await;
    assert_eq!((s, code(&v)), (409, "ATTEMPT_QUEUED"), "{v}");
    assert_eq!(count_rows(&lab.h, "work_queue").await, 1);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(lab.h.spawn_count(), 0);
    lab.h.server_env.pop();
    lab.h.restart_server_sigkill().await;
    lab.completed(&sid).await;
}

/// E04.04: between the registration and its turn the directory was replaced by a link to a place that
/// is taken. The place counts, not the name; and a link that leads out of the root is no workspace.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_directory_replaced_by_a_link_is_judged_by_where_it_leads() {
    let lab = lab_with(&[MANY]).await;
    let other = lab.workspace("other-ws").await;
    let a = lab.create(HOLD, "req-qln-0001").await;
    lab.running(&a).await;
    let dir = lab.h.workspace_root.join("other-ws");
    std::fs::remove_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(lab.h.workspace_root.join("e03-ws"), &dir).unwrap();
    let b = waits(
        &lab.try_create(&other, ONE, "req-qln-0002").await,
        &["WORKSPACE_BUSY"],
    );
    std::fs::remove_file(&dir).unwrap();
    std::os::unix::fs::symlink(&lab.h.state_dir, &dir).unwrap();
    lab.waits_for(&b, &["WORKSPACE_UNAVAILABLE"]).await;
    std::fs::remove_file(&dir).unwrap();
    std::fs::create_dir(&dir).unwrap();
    lab.completed(&b).await;
    assert_eq!(lab.sent_to("other-ws", ONE), 1);
}

/// Who is next: the higher priority first, then who came first. The work of somebody who has lost
/// access waits, says why, and keeps nobody else back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_order_and_an_owner_without_access() {
    let lab = lab().await;
    let mallory = r2c_other_login(&lab.h, "mallory").await;
    std::fs::create_dir(lab.h.workspace_root.join("their-ws")).unwrap();
    let theirs = lab.h.register_workspace(&mallory, "their-ws").await;
    let (wb, wc) = (lab.workspace("ws-b").await, lab.workspace("ws-c").await);
    let a = lab.create(HOLD, "req-qor-0001").await;
    lab.running(&a).await;
    let body = json!({"workspace_id": theirs, "prompt": ONE, "client_request_id": "req-qor-0002"});
    let answer = lab.h.call(&mallory, "POST", "/sessions", Some(&body)).await;
    let m = waits(&answer, &[SLOT]);
    let b = waits(&lab.try_create(&wb, ONE, "req-qor-0003").await, &[SLOT]);
    let c = waits(&lab.try_create(&wc, HOLD, "req-qor-0004").await, &[SLOT]);
    let q = format!("UPDATE work_queue SET priority=5 WHERE hq_session_id='{c}'; RETURN 1;");
    let _: Option<i64> = ask_db(&lab.h, &q).await.take(1).unwrap();
    assert_eq!(lab.get(&c).await["queue"]["position"], 1);
    // Told among the caller's own: what mallory has in between is not counted.
    assert_eq!(lab.get(&b).await["queue"]["position"], 2);
    let gone = json!({"principal": "mallory"});
    let (s, v) = lab
        .h
        .call(&mallory, "POST", "/admin/revoke", Some(&gone))
        .await;
    assert_eq!(s, 200, "{v}");
    lab.cancel(&a).await;
    lab.running(&c).await;
    assert_eq!(lab.get(&b).await["status"], "queued");
    lab.cancel(&c).await;
    lab.completed(&b).await;
    let e = lab.entry(&m).await;
    assert_eq!(e.state, "WAITING");
    assert!(e.reasons_json.contains("OWNER_REVOKED"), "{e:?}");
    assert_eq!((lab.h.spawn_count(), lab.sent_to("their-ws", ONE)), (3, 0));
}

// ------------------------------------------------------------------ E0403-R1: refusals at dispatch

/// The Executor refuses every spawn with the code in this file, before it records anything, and
/// notes each refusal (test builds only).
struct Refuse(std::path::PathBuf);

impl Refuse {
    async fn lab(name: &str) -> (Refuse, Lab) {
        let file = std::env::temp_dir().join(format!("ahq-refuse-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(file.with_extension("log"));
        let path = file.to_str().unwrap().to_string();
        let lab = lab_with(&[("AHQ_TEST_REFUSE_FILE", &path)]).await;
        (Refuse(file), lab)
    }

    fn with(&self, code: &str) {
        std::fs::write(&self.0, code).unwrap();
    }

    fn stop(&self) {
        std::fs::remove_file(&self.0).unwrap();
    }

    fn times(&self) -> usize {
        let log = std::fs::read_to_string(self.0.with_extension("log")).unwrap_or_default();
        log.lines().count()
    }
}

const TRANSIENT: [&str; 4] = [
    "RUNTIME_BUSY",
    "CAPACITY_INSUFFICIENT",
    "POLICY_CHANGED",
    "EXECUTOR_CLOSING",
];

/// A refusal that will pass leaves the work in the queue, with its identity and its context, holding
/// nothing; it is tried again at growing intervals and runs exactly once when the refusal ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_a_refusal_that_will_pass_keeps_the_work() {
    let (refuse, lab) = Refuse::lab("transient").await;
    for (i, code) in TRANSIENT.iter().enumerate() {
        refuse.with(code);
        let before = (refuse.times(), lab.h.spawn_count());
        let ws = lab.workspace(&format!("ws-r1-{i}")).await;
        let prompt = format!("Create R{i}.txt containing exactly R_OK.");
        let crid = format!("req-r1-000{i}");
        let answer = lab.try_create(&ws, &prompt, &crid).await;
        assert_eq!(answer.0, 202, "{}", answer.1);
        let sid = waits(&answer, &[code]);
        let v = lab.get(&sid).await;
        assert_eq!(v["attempts"][0]["phase"], "QUEUED", "{v}");
        assert_eq!(v["workspace_reservation"]["state"], "released", "{v}");
        let context = v["work_context"].clone();
        let aid = format!("{sid}-a1");
        tokio::time::sleep(Duration::from_secs(3)).await;
        let tried = refuse.times() - before.0;
        assert!((2..=5).contains(&tried), "{code}: {tried} tries in 3 s");
        assert_eq!(lab.h.spawn_count(), before.1);
        assert!(lab.holders().await.is_empty());
        refuse.stop();
        let v = lab.completed(&sid).await;
        assert_eq!(v["work_context"], context);
        assert_eq!(v["attempts"].as_array().unwrap().len(), 1);
        assert_eq!(v["attempts"][0]["attempt_id"], aid.as_str());
        assert_eq!(lab.h.spawn_count(), before.1 + 1);
        assert_eq!(lab.sent_to(&format!("ws-r1-{i}"), &prompt), 1);
        assert!(lab.holders().await.is_empty());
    }
}

/// The one that was refused stays first; nobody behind it goes past while it backs off, and it can
/// still be cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_backing_off_keeps_the_order_and_can_be_cancelled() {
    let (refuse, mut lab) = Refuse::lab("order").await;
    // A long pause between tries: while the first is being sent again it is not in the line, so a
    // place read at that moment is another one. The places are read inside the first pause.
    lab.h
        .server_env
        .push(("AHQ_QUEUE_BACKOFF_MS", "8000".into()));
    lab.h.restart_server_sigkill().await;
    let (wb, wc) = (lab.workspace("ws-b").await, lab.workspace("ws-c").await);
    refuse.with("RUNTIME_BUSY");
    let first = waits(
        &lab.try_create(&lab.wid, HOLD, "req-r1o-0001").await,
        &["RUNTIME_BUSY"],
    );
    let second = lab.try_create(&wb, ONE, "req-r1o-0002").await;
    let second = waits(&second, &["RUNTIME_BUSY"]);
    let third = lab.try_create(&wc, ONE, "req-r1o-0003").await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(refuse.times(), 1, "read before the first is tried again");
    assert_eq!(lab.get(&second).await["queue"]["position"], 2);
    assert_eq!(refuse.times(), 1, "read before the first is tried again");
    lab.cancel(&third).await;
    refuse.stop();
    lab.running(&first).await;
    assert_eq!(lab.get(&second).await["status"], "queued");
    assert_eq!(lab.h.spawn_count(), 1);
    lab.cancel(&first).await;
    lab.completed(&second).await;
    assert_eq!(lab.get(&third).await["status"], "cancelled");
    assert_eq!(lab.h.spawn_count(), 2);
    assert!(lab.holders().await.is_empty());
}

/// A refusal that will not pass ends the attempt and is not tried again; one that proves nothing is
/// looked up, never sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_a_permanent_or_unclear_refusal_is_not_repeated() {
    let (refuse, lab) = Refuse::lab("permanent").await;
    refuse.with("INVALID_REQUEST");
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r1p-0001").await;
    assert!(s >= 400, "{s} {v}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(refuse.times(), 1);
    let (_, list) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"][0]["status"], "failed", "{list}");
    assert!(lab.holders().await.is_empty());

    refuse.with("LEDGER_ERROR");
    let ws = lab.workspace("ws-u").await;
    lab.try_create(&ws, ONE, "req-r1p-0002").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(refuse.times(), 2);
    refuse.stop();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(lab.h.spawn_count(), 0, "nothing is sent again on a guess");
}

// ------------------------------------------------------------------ E0403-R2: request continuity

/// An answer that never arrived: the browser finds the request by the id it kept, sending it again is
/// the same request, and the same words under a new id are a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2_a_request_is_found_again_by_its_id() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-r2c-0001").await;
    lab.running(&sid).await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let find = |cookie: String, id: &'static str| {
        let h = &lab.h;
        async move {
            h.call(&cookie, "GET", &format!("/requests/{id}"), None)
                .await
        }
    };
    let (s, v) = find(lab.cookie.clone(), "req-r2c-0001").await;
    assert_eq!(
        (s, &v["found"], &v["session_id"]),
        (200, &json!(true), &json!(sid)),
        "{v}"
    );
    let (s, v) = find(lab.cookie.clone(), "req-r2c-9999").await;
    assert_eq!((s, &v["found"]), (200, &json!(false)), "{v}");
    let other = r2c_other_login(&lab.h, "mallory").await;
    let (_, v) = find(other, "req-r2c-0001").await;
    assert_eq!(v["found"], false, "{v}");
    let (s, v) = lab.try_create(&lab.wid, HOLD, "req-r2c-0001").await;
    assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    assert_eq!(lab.h.spawn_count(), 1);
    let (s, v) = lab.try_create(&lab.wid, HOLD, "req-r2c-0002").await;
    assert_eq!(s, 202, "{v}");
    assert_ne!(v["id"], json!(sid));
}
