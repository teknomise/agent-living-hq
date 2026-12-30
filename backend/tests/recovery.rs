//! AHQ-E04.08 and E04.09: checkpoints and recovery, with real processes (SurrealDB, Executor,
//! Control Plane) and a fake runtime. T-numbers are those of the work order. T09 also lives in
//! `streaming`, T27 also in the adapted R3 suite, T28 is every older suite.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

impl Lab {
    /// A session whose runtime now waits for a decision.
    async fn create_asking(&self, crid: &str) -> String {
        let sid = self.create(ASK, crid).await;
        until("a permission request", 30, || async {
            let v = self.get(&sid).await;
            v["pending_permissions"][0].is_object().then_some(())
        })
        .await;
        sid
    }

    /// Approve the request the session shows.
    async fn post_first_permission(&self, sid: &str) -> u16 {
        let v = self.get(sid).await;
        let rid = v["pending_permissions"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let path = format!("permissions/{rid}/reply");
        self.post(sid, &path, json!({"decision": "once"})).await.0
    }

    async fn continuity(&self, sid: &str) -> Value {
        let path = format!("/sessions/{sid}/continuity");
        let (s, v) = self.h.call(&self.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{v}");
        v
    }

    /// Until the continuity view satisfies `ok`.
    async fn shows(&self, sid: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let t0 = Instant::now();
        loop {
            let v = self.continuity(sid).await;
            if ok(&v) {
                return v;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "timeout: {what}: {v}"
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    async fn recover(&self, sid: &str, action: &str) -> (u16, Value) {
        let v = self.continuity(sid).await;
        let b = json!({"action": action, "attempt_id": v["attempt_id"], "phase": v["phase"],
                       "seen": v["workspace"]["digest"]});
        self.post(sid, "recovery", b).await
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.h.workspace_root.join("e03-ws").join(name)
    }

    async fn checkpoints(&self, sid: &str) -> Vec<agent_hq_backend::checkpoint::Checkpoint> {
        let j = r2a_journal(&self.h).await;
        let mut all = j.checkpoints(sid).await.unwrap();
        all.reverse();
        all
    }
}

fn codes(v: &Value) -> Vec<&str> {
    let all = v["conditions"].as_array().unwrap();
    all.iter().map(|c| c["code"].as_str().unwrap()).collect()
}

fn actions(v: &Value) -> Vec<&str> {
    let all = v["actions"].as_array().unwrap();
    all.iter().map(|a| a.as_str().unwrap()).collect()
}

fn mode(v: &Value) -> &str {
    v["continuity"]["mode"].as_str().unwrap()
}

/// T01, T04: a checkpoint at each thing that changes where the work stands, numbered without gaps,
/// and none for looking. It says only what is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t04_checkpoints_follow_the_work() {
    let lab = lab().await;
    let sid = lab.create_asking("req-c01-0001").await;
    let v = lab
        .shows(&sid, "asked", |v| {
            v["checkpoint"]["reason"] == "attention_requested"
        })
        .await;
    let context = &v["checkpoint"]["context"];
    assert_eq!(context["pending_attention"][0]["kind"], "permission", "{v}");
    assert!(context["remaining"].is_null());
    assert_eq!(v["continuity"]["mode"], "reconnect");
    assert_eq!(lab.post_first_permission(&sid).await, 200);
    lab.completed(&sid).await;
    let v = lab
        .shows(&sid, "completed", |v| {
            v["checkpoint"]["reason"] == "instruction_completed"
        })
        .await;
    let context = &v["checkpoint"]["context"];
    assert_eq!(context["objective"], ASK);
    let changed = context["done"][0]["changed_files"].as_array().unwrap();
    assert!(changed.contains(&json!("ASKED.txt")), "{v}");
    assert_eq!(
        v["checkpoint"]["native_session_id"],
        lab.get(&sid).await["native_session_id"]
    );
    let all = lab.checkpoints(&sid).await;
    let reasons: Vec<&str> = all.iter().map(|c| c.reason.as_str()).collect();
    for wanted in ["accepted", "before_dispatch", "attention_requested"] {
        assert!(reasons.contains(&wanted), "{wanted}: {reasons:?}");
    }
    let numbers: Vec<i64> = all.iter().map(|c| c.revision).collect();
    assert_eq!(numbers, (1..=all.len() as i64).collect::<Vec<_>>());
    assert!(all.iter().all(|c| c.is_intact() && c.hq_session_id == sid));
    // Looking again and again writes nothing.
    for _ in 0..5 {
        lab.get(&sid).await;
        lab.continuity(&sid).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(lab.checkpoints(&sid).await.len(), all.len());
}

/// T02, T10, T17, T23: after a Control Plane restart the checkpoint and the request are there, and
/// nothing is started a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t02_t10_t17_t23_a_restart_while_asking() {
    let mut lab = lab().await;
    let sid = lab.create_asking("req-c02-0001").await;
    let before = lab
        .shows(&sid, "asked", |v| {
            v["checkpoint"]["reason"] == "attention_requested"
        })
        .await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let after = lab
        .shows(&sid, "asked again", |v| {
            v["checkpoint"]["context"]["pending_attention"][0]["state"] == "OPEN"
                && v["continuity"]["mode"] == "reconnect"
        })
        .await;
    assert_eq!(after["attempt_id"], before["attempt_id"]);
    assert_eq!(
        after["checkpoint"]["native_session_id"],
        before["checkpoint"]["native_session_id"]
    );
    let first = before["checkpoint"]["revision"].as_i64().unwrap();
    assert!(after["checkpoint"]["revision"].as_i64().unwrap() >= first);
    assert_eq!(lab.post_first_permission(&sid).await, 200);
    lab.completed(&sid).await;
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
}

/// T03, T07: sessions do not share checkpoints, and a follow-up stays on the same native session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_t07_sessions_apart_and_the_same_native_session() {
    let lab = lab().await;
    let one = lab.create(ONE, "req-c03-0001").await;
    lab.completed(&one).await;
    let two = lab
        .create("Create TWO.txt containing exactly TWO_OK.", "req-c03-0002")
        .await;
    lab.completed(&two).await;
    let native = lab.get(&one).await["native_session_id"].clone();
    for sid in [&one, &two] {
        let all = lab.checkpoints(sid).await;
        assert!(!all.is_empty());
        assert!(all
            .iter()
            .all(|c| &c.hq_session_id == sid && c.attempt_id.starts_with(sid.as_str())));
    }
    let v = lab.continuity(&one).await;
    assert_eq!(mode(&v), "follow_up_native", "{v}");
    assert!(actions(&v).contains(&"send_follow_up"));
    let (s, a) = lab
        .say(
            &one,
            "Create SECOND.txt containing exactly SECOND_OK.",
            "req-c03-0003",
        )
        .await;
    assert_eq!(s, 201, "{a}");
    lab.completed(&one).await;
    let v = lab
        .shows(&one, "second done", |v| {
            v["checkpoint"]["attempt_no"] == 2 && v["checkpoint"]["phase"] == "COMPLETED"
        })
        .await;
    assert_eq!(v["checkpoint"]["native_session_id"], native);
    assert_eq!(
        v["checkpoint"]["context"]["done"].as_array().unwrap().len(),
        2
    );
}

/// T05: a checkpoint that does not match its digest is told and not used.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_a_damaged_checkpoint_is_not_used() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-c05-0001").await;
    lab.completed(&sid).await;
    let good = lab
        .shows(&sid, "completed", |v| {
            v["checkpoint"]["reason"] == "instruction_completed"
        })
        .await;
    let latest = good["checkpoint"]["revision"].as_i64().unwrap();
    let q = format!(
        "UPDATE context_checkpoint SET body_json='{{\"objective\":\"made up\"}}' \
         WHERE revision={latest};"
    );
    r2b_sql(&lab.h, &q).await;
    let v = lab.continuity(&sid).await;
    assert!(codes(&v).contains(&"CHECKPOINT_INVALID"), "{v}");
    assert_eq!(v["checkpoint"]["revision"], latest - 1);
    assert_eq!(v["history"][0]["valid"], false);
    assert_ne!(v["checkpoint"]["context"]["objective"], "made up");
}

/// T06, T24: a change made by somebody else is seen, named and asks for a look. Nothing of it is
/// touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t24_an_outside_change_is_seen_and_left_alone() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-c06-0001").await;
    lab.completed(&sid).await;
    lab.shows(&sid, "unchanged", |v| {
        v["checkpoint"]["reason"] == "instruction_completed"
            && v["workspace"]["status"] == "unchanged"
    })
    .await;
    std::fs::write(lab.file("mine.txt"), "by hand").unwrap();
    std::fs::write(lab.file("ONE.txt"), "edited by hand").unwrap();
    let v = lab.continuity(&sid).await;
    assert_eq!(v["workspace"]["status"], "external", "{v}");
    assert_eq!(v["workspace"]["needs_review"], true);
    assert!(codes(&v).contains(&"WORKSPACE_CHANGED_OUTSIDE"));
    assert!(actions(&v).contains(&"review_workspace"));
    let changes = v["workspace"]["changes"].as_array().unwrap();
    assert!(changes.iter().all(|c| c["by"] == "external"), "{v}");
    assert_eq!(changes.len(), 2);
    // What arrived after the person looked is not reviewed by their press.
    std::fs::write(lab.file("later.txt"), "after the look").unwrap();
    let b = json!({"action": "review_workspace", "attempt_id": v["attempt_id"],
                   "phase": v["phase"], "seen": v["workspace"]["digest"]});
    let (s, a) = lab.post(&sid, "recovery", b).await;
    assert_eq!((s, code(&a)), (409, "STALE_COMMAND"), "{a}");
    assert_eq!(
        lab.continuity(&sid).await["workspace"]["needs_review"],
        true
    );
    let (s, a) = lab.recover(&sid, "review_workspace").await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["workspace"]["status"], "unchanged", "{a}");
    assert_eq!(a["checkpoint"]["reason"], "workspace_reviewed");
    assert!(!codes(&a).contains(&"WORKSPACE_CHANGED_OUTSIDE"), "{a}");
    assert_eq!(
        std::fs::read_to_string(lab.file("mine.txt")).unwrap(),
        "by hand"
    );
    assert_eq!(
        std::fs::read_to_string(lab.file("ONE.txt")).unwrap(),
        "edited by hand"
    );
    std::fs::remove_dir_all(lab.h.workspace_root.join("e03-ws")).unwrap();
    assert_eq!(
        lab.continuity(&sid).await["workspace"]["status"],
        "unavailable"
    );
}

/// T08 (R3-03): the browser goes away while the instruction is being sent. It is carried out once
/// and the registry follows it, without anybody opening the session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_a_browser_that_leaves_during_dispatch() {
    use tokio::io::AsyncWriteExt;
    let lab = lab().await;
    let mut taken = 0;
    for (n, pause) in [0u64, 5, 15, 40, 90, 200].into_iter().enumerate() {
        let body = json!({"workspace_id": lab.wid, "prompt": ONE,
                          "client_request_id": format!("req-c08-{n:04}")})
        .to_string();
        let host = format!("127.0.0.1:{}", lab.h.port);
        let head = format!(
            "POST /sessions HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\n\
             x-ahq-csrf: 1\r\ncookie: ahq_session={}\r\ncontent-type: application/json\r\n\
             content-length: {}\r\n\r\n{body}",
            lab.cookie,
            body.len()
        );
        let mut socket = tokio::net::TcpStream::connect(&host).await.unwrap();
        socket.write_all(head.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(pause)).await;
        drop(socket);
        // Two ends are allowed: taken in and finished by itself, or never taken in at all (the
        // browser was gone before the request had been read). Nothing in between.
        // The list alone, which does not reconcile anything.
        let arrived = std::time::Instant::now();
        let listed = std::cell::Cell::new(false);
        until("completed by itself, or never taken in", 30, || {
            let gave_up = arrived.elapsed() > Duration::from_secs(5);
            let (lab, listed) = (&lab, &listed);
            async move {
                let (_, v) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
                let all = v["sessions"].as_array().unwrap().clone();
                listed.set(all.len() == taken + 1);
                let done = all.iter().all(|s| s["status"] == "completed");
                (done && (listed.get() || gave_up)).then_some(())
            }
        })
        .await;
        taken += usize::from(listed.get());
    }
    // The browser that waited longest was certainly heard.
    assert!(taken >= 1, "no request was ever taken in");
    assert_eq!(lab.h.spawn_count(), taken as u64);
}

/// T11, T23: the Control Plane dies while it dispatches. Whatever the moment, the instruction runs
/// at most once and ends up settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_t23_a_crash_during_dispatch() {
    let mut lab = lab().await;
    let mut spawned = 0;
    for (n, pause) in [2u64, 25, 60, 120].into_iter().enumerate() {
        let port = lab.h.port;
        let cookie = lab.cookie.clone();
        let body = json!({"workspace_id": lab.wid, "prompt": ONE,
                          "client_request_id": format!("req-c11-{n:04}")});
        let sent = body.clone();
        let asking = tokio::spawn(async move {
            let headers = vec![
                ("cookie".to_string(), format!("ahq_session={cookie}")),
                ("x-ahq-csrf".to_string(), "1".to_string()),
            ];
            let _ = raw(port, "POST", "/sessions", Some(&sent), &headers).await;
        });
        tokio::time::sleep(Duration::from_millis(pause)).await;
        lab.h.restart_server_sigkill().await;
        let _ = asking.await;
        lab.cookie = lab.h.login().await;
        // The browser asks again with the same id.
        let (s, v) = lab
            .h
            .call(&lab.cookie, "POST", "/sessions", Some(&body))
            .await;
        assert!([200, 201, 202].contains(&s), "{s} {v}");
        let sid = v["id"].as_str().unwrap().to_string();
        let v = until("settled", 40, || async {
            let v = lab.get(&sid).await;
            ["completed", "failed"]
                .contains(&v["status"].as_str().unwrap())
                .then_some(v)
        })
        .await;
        let now = lab.h.spawn_count();
        assert!(now - spawned <= 1, "{v}");
        if v["status"] == "completed" {
            assert_eq!(now - spawned, 1, "{v}");
        }
        spawned = now;
    }
}

/// T12: a graceful stop of the Executor ends what it ran with proof, and that is written down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_a_graceful_shutdown_of_the_executor() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-c12-0001").await;
    lab.running(&sid).await;
    lab.signal(libc::SIGTERM);
    let _ = lab.h.executor.take().unwrap().wait().await;
    // What it wrote down about the end is read by its successor.
    lab.h.spawn_executor().await;
    let v = lab
        .shows(&sid, "ended", |v| {
            ["CANCELLED", "FAILED"].contains(&v["phase"].as_str().unwrap_or(""))
        })
        .await;
    let v = lab
        .shows(&sid, "written down", |c| {
            c["checkpoint"]["phase"] == v["phase"]
        })
        .await;
    assert_eq!(mode(&v), "resume_native", "{v}");
    assert!(actions(&v).contains(&"start_from_checkpoint"), "{v}");
}

/// T13, T14, T19, T20, T25: the Executor dies and another takes its place. Nothing is called done,
/// nothing is started in its place, what is held stays held. Stopping what it left frees the slot
/// and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t13_t14_t19_t20_t25_a_replaced_executor() {
    let mut lab = lab().await;
    let other = lab.workspace("other-ws").await;
    let sid = lab.create("HOLD TOOL DETACH", "req-c13-0001").await;
    lab.running(&sid).await;
    let tool = lab.pid("e03-ws", "tool.pid").await;
    lab.kill_executor().await;
    let v = lab
        .shows(&sid, "unreachable", |v| {
            codes(v).contains(&"EXECUTOR_UNREACHABLE")
        })
        .await;
    assert_eq!(actions(&v), ["check_again"]);
    lab.h.spawn_executor().await;
    // What is held is said once the attempt is recorded as unresolved, which may follow the sight
    // of its leftovers by a moment.
    let v = lab
        .shows(&sid, "replaced and held", |v| {
            [
                "LEFTOVER_PROCESSES",
                "EXECUTOR_REPLACED",
                "WORKSPACE_HELD",
                "RESOURCE_HELD",
            ]
            .iter()
            .all(|wanted| codes(v).contains(wanted))
        })
        .await;
    assert_eq!(actions(&v), ["check_again", "stop_leftovers"]);
    assert_eq!(mode(&v), "blocked_unresolved");
    assert_ne!(lab.get(&sid).await["status"], "completed");
    let a = lab.try_create(&other, ONE, "req-c13-0002").await;
    let waiting = waits(&a, &["UNRESOLVED_EXECUTION"]);
    assert_eq!(lab.h.spawn_count(), 1);

    let (s, a) = lab.recover(&sid, "stop_leftovers").await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["outcome"]["result"], "ENDED", "{a}");
    gone(tool).await;
    // The slot is free; the attempt and its workspace are not.
    lab.completed(&waiting).await;
    let v = lab.continuity(&sid).await;
    assert_eq!(v["phase"], "UNKNOWN", "{v}");
    assert!(codes(&v).contains(&"WORKSPACE_HELD"), "{v}");
    assert!(!codes(&v).contains(&"LEFTOVER_PROCESSES"), "{v}");
    let (s, a) = lab.say(&sid, ONE, "req-c13-0003").await;
    assert_eq!((s, code(&a)), (409, "ATTEMPT_UNRESOLVED"), "{a}");
    assert_eq!(v["audit"][0]["action"], "stop_leftovers");
}

/// T19, T20 (E0402-R3, E0405-R4, E0404-R3): after the host booted again nothing of the old processes
/// can be alive: the attempt ends, as failed and unchecked, and gives back what it held. A restart
/// of the Executor alone proves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t19_t20_another_boot_of_the_host_ends_what_was_held() {
    for ledger_lost in [false, true] {
        let dir =
            std::env::temp_dir().join(format!("ahq-boot-{}-{ledger_lost}", std::process::id()));
        std::fs::write(&dir, "boot-1\n").unwrap();
        let mut lab = lab_with(&[("AHQ_TEST_BOOT_ID_FILE", dir.to_str().unwrap())]).await;
        let sid = lab.create("HOLD", "req-c19-0001").await;
        lab.running(&sid).await;
        let runtime = lab.pid("e03-ws", "fake-server.pid").await;
        lab.kill_executor().await;
        kill(runtime);
        gone(runtime).await;
        if ledger_lost {
            for f in std::fs::read_dir(&lab.h.state_dir).unwrap() {
                let f = f.unwrap();
                let name = f.file_name().into_string().unwrap();
                if name.starts_with("ledger") || name.starts_with("epoch") {
                    std::fs::remove_file(f.path()).unwrap();
                }
            }
        }
        lab.h.spawn_executor().await;
        // Same boot: held, whatever else is true.
        lab.shows(&sid, "held", |v| codes(v).contains(&"EXECUTOR_REPLACED"))
            .await;
        lab.still_held(&sid).await;
        std::fs::write(lab.file("by-hand.txt"), "mine").unwrap();
        std::fs::write(&dir, "boot-2\n").unwrap();
        let v = lab
            .shows(&sid, "rebooted", |v| codes(v).contains(&"HOST_REBOOTED"))
            .await;
        assert_eq!(v["phase"], "FAILED", "{v}");
        assert!(!codes(&v).contains(&"WORKSPACE_HELD"), "{v}");
        assert!(actions(&v).contains(&"start_from_checkpoint"), "{v}");
        let v = lab
            // Also after a newer checkpoint took the file in: still listed, still unreviewed.
            .shows(&sid, "asks for a look", |v| {
                codes(v).contains(&"WORKSPACE_CHANGED_OUTSIDE")
                    && v["checkpoint"]["phase"] == "FAILED"
            })
            .await;
        let context = &v["checkpoint"]["context"];
        assert_eq!(context["done"][0]["changed_files"], json!([]), "{v}");
        // Who wrote it cannot be told, so it is claimed for neither side.
        assert_eq!(v["workspace"]["status"], "undetermined", "{v}");
        let mine = v["workspace"]["changes"].as_array().unwrap();
        let mine = mine.iter().find(|c| c["path"] == "by-hand.txt").unwrap();
        assert_eq!(mine["by"], "unknown", "{v}");
        assert!(!lab.claimed(&sid).await);
        assert_eq!(lab.h.spawn_count(), 1, "nothing was started in its place");
        let next = lab.create(ONE, "req-c19-0002").await;
        lab.completed(&next).await;
        let _ = std::fs::remove_file(&dir);
    }
}

/// T15: the ledger that knew is gone. Said as such; only another look is offered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_a_lost_ledger_is_not_guessed() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-c15-0001").await;
    lab.running(&sid).await;
    let runtime = lab.pid("e03-ws", "fake-server.pid").await;
    lab.kill_executor().await;
    kill(runtime);
    gone(runtime).await;
    for f in std::fs::read_dir(&lab.h.state_dir).unwrap() {
        let f = f.unwrap();
        let name = f.file_name().into_string().unwrap();
        if name.starts_with("ledger") || name.starts_with("epoch") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    lab.h.spawn_executor().await;
    lab.link("responsive").await;
    let v = lab
        .shows(&sid, "not comparable", |v| {
            codes(v).contains(&"LEDGER_NOT_COMPARABLE") && v["phase"] == "UNKNOWN"
        })
        .await;
    assert_eq!(actions(&v), ["check_again"], "{v}");
    assert_eq!(v["phase"], "UNKNOWN");
    lab.still_held(&sid).await;
}

/// T16: the database stops answering while a request is being recorded. It is told as unknown, and
/// asking again with the same id gives one session and one execution.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t16_a_database_that_times_out() {
    let lab = lab().await;
    let db = lab.h.surreal.as_ref().unwrap().id().unwrap() as i32;
    let body = json!({"workspace_id": lab.wid, "prompt": ONE, "client_request_id": "req-c16-0001"});
    assert_eq!(unsafe { libc::kill(db, libc::SIGSTOP) }, 0);
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/sessions", Some(&body))
        .await;
    assert_eq!(unsafe { libc::kill(db, libc::SIGCONT) }, 0);
    assert!([503, 504].contains(&s), "{s} {v}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/sessions", Some(&body))
        .await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    let sid = v["id"].as_str().unwrap().to_string();
    lab.completed(&sid).await;
    let (_, v) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
    assert_eq!(v["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(lab.h.spawn_count(), 1);
}

/// T18: the answer to a permission reply is lost. It reaches the runtime once, and the command ends
/// up saying what the runtime did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t18_a_permission_reply_with_no_answer() {
    let lab = lab().await;
    let prompt = "ASK LOSTREPLY Create ASKED.txt containing exactly ASKED_OK.";
    let sid = lab.create(prompt, "req-c18-0001").await;
    until("a permission request", 30, || async {
        lab.get(&sid).await["pending_permissions"][0]
            .is_object()
            .then_some(())
    })
    .await;
    lab.post_first_permission(&sid).await;
    // Pressing again sends nothing more.
    let v = lab.get(&sid).await;
    if v["pending_permissions"][0].is_object() {
        lab.post_first_permission(&sid).await;
    }
    lab.completed(&sid).await;
    let log = oc_log(&lab.h);
    assert_eq!(log.lines().filter(|l| l.starts_with("reply ")).count(), 1);
}

/// T21, T22: looking again changes nothing however often; only the owner may act, and only on what
/// is there now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t21_t22_repeated_and_refused_recovery() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-c21-0001").await;
    lab.running(&sid).await;
    for _ in 0..3 {
        let (s, v) = lab.recover(&sid, "check_again").await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(v["outcome"]["asked"], true);
    }
    let v = lab.continuity(&sid).await;
    assert_eq!(v["audit"].as_array().unwrap().len(), 3);
    // Nothing happened in between, so nothing new is written down (E04.08: no duplicates).
    let written = v["history"].as_array().unwrap().len();
    let (s, v) = lab.recover(&sid, "check_again").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["history"].as_array().unwrap().len(), written, "{v}");
    assert_eq!(lab.h.spawn_count(), 1);
    let other = r2c_other_login(&lab.h, "mallory").await;
    let base = format!("/sessions/{sid}");
    let act = json!({"action": "check_again", "attempt_id": v["attempt_id"], "phase": v["phase"]});
    let path = format!("{base}/recovery");
    let (s, a) = lab.h.call(&other, "POST", &path, Some(&act)).await;
    assert_eq!(s, 403, "{a}");
    let (s, a) = lab
        .h
        .call(&other, "GET", &format!("{base}/continuity"), None)
        .await;
    assert_eq!(s, 403, "{a}");
    let cookie = [("cookie".to_string(), format!("ahq_session={}", lab.cookie))];
    let (s, _, text) = raw(lab.h.port, "POST", &path, Some(&act), &cookie)
        .await
        .unwrap();
    assert_eq!(s, 403, "{text}");
    for (action, attempt, phase, want) in [
        (
            "check_again",
            format!("{sid}-a9"),
            v["phase"].clone(),
            "STALE_COMMAND",
        ),
        (
            "check_again",
            format!("{sid}-a1"),
            json!("COMPLETED"),
            "STALE_COMMAND",
        ),
        (
            "start_from_checkpoint",
            format!("{sid}-a1"),
            v["phase"].clone(),
            "ACTION_NOT_AVAILABLE",
        ),
        (
            "stop_leftovers",
            format!("{sid}-a1"),
            v["phase"].clone(),
            "ACTION_NOT_AVAILABLE",
        ),
    ] {
        let b = json!({"action": action, "attempt_id": attempt, "phase": phase});
        let (s, a) = lab.post(&sid, "recovery", b).await;
        assert_eq!((s, code(&a)), (409, want), "{action}: {a}");
    }
    assert_eq!(lab.h.spawn_count(), 1);
}

/// T26: the runtime lost the native session. A new execution is told what was recorded, says what
/// was not, and pressing twice makes one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t26_a_new_execution_from_a_checkpoint() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-c26-0001").await;
    lab.completed(&sid).await;
    std::fs::remove_file(lab.file(".fake-oc-state.json")).unwrap();
    let (s, a) = lab
        .say(
            &sid,
            "Create TWO.txt containing exactly TWO_OK.",
            "req-c26-0002",
        )
        .await;
    assert_eq!(s, 201, "{a}");
    let v = lab
        .shows(&sid, "lost", |v| {
            codes(v).contains(&"NATIVE_SESSION_UNAVAILABLE")
        })
        .await;
    assert_eq!(mode(&v), "new_from_checkpoint", "{v}");
    assert!(!actions(&v).contains(&"send_follow_up"), "{v}");
    let (s, one) = lab.recover(&sid, "start_from_checkpoint").await;
    assert_eq!(s, 200, "{one}");
    let new = one["outcome"]["new_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new, sid);
    lab.h.wait_session(&lab.cookie, &new, "completed", 40).await;
    let told = lab.get(&new).await["attempts"][0]["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(told.contains(ONE), "{told}");
    assert!(told.contains("Scope: tidak dicatat"), "{told}");
    assert!(told.contains("belum diketahui"), "{told}");
    // Also after something moved and a later checkpoint was written.
    std::fs::write(lab.file("moved.txt"), "moved").unwrap();
    let (s, again) = lab.recover(&sid, "start_from_checkpoint").await;
    assert_eq!(s, 200, "{again}");
    let second = again["outcome"]["new_session_id"].as_str().unwrap();
    assert_eq!(second, new, "{again}");
    // A third press finds a newer checkpoint than the first one used.
    let (s, again) = lab.recover(&sid, "start_from_checkpoint").await;
    assert_eq!(s, 200, "{again}");
    let second = again["outcome"]["new_session_id"].as_str().unwrap();
    let (_, all) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
    assert_eq!(second, new, "{again}");
    assert_eq!(all["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T27 (R3-04): while instructions follow each other, one answer never mixes two states.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t27_one_answer_is_one_state() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-c27-0001").await;
    lab.completed(&sid).await;
    let done = std::sync::atomic::AtomicBool::new(false);
    let write = async {
        for n in 0..6 {
            let (s, v) = lab.say(&sid, ONE, &format!("req-c27-1{n:03}")).await;
            assert_eq!(s, 201, "{v}");
            lab.completed(&sid).await;
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    };
    let read = async {
        let mut seen = 0;
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
            let v = lab.get(&sid).await;
            let last = v["attempts"].as_array().unwrap().last().unwrap().clone();
            let settled =
                ["completed", "failed", "cancelled"].contains(&v["status"].as_str().unwrap());
            let ended =
                ["COMPLETED", "FAILED", "CANCELLED"].contains(&last["phase"].as_str().unwrap());
            assert_eq!(settled, ended, "{} {}", v["status"], last["phase"]);
            // (What waits holds no workspace yet, or has given it back.)
            if let Some(writer) = v["workspace_reservation"]
                .as_object()
                .filter(|_| last["phase"] != "QUEUED")
            {
                assert_eq!(
                    writer["state"] == "held",
                    !ended,
                    "{} {} {writer:?}",
                    v["status"],
                    last["phase"]
                );
            }
            seen += 1;
        }
        seen
    };
    let (_, seen) = tokio::join!(write, read);
    assert!(seen > 20, "{seen}");
}

/// T20: a stop that was never proven does not keep the workspace for ever once the host has booted
/// again, also when the Executor wrote its (unproven) end down on the way out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t20_an_unproven_stop_ends_with_the_boot() {
    for graceful in [false, true] {
        let boot = std::env::temp_dir().join(format!("ahq-stop-{}-{graceful}", std::process::id()));
        std::fs::write(&boot, "boot-1\n").unwrap();
        let mut lab = lab_with(&[("AHQ_TEST_BOOT_ID_FILE", boot.to_str().unwrap())]).await;
        let sid = lab.create("HOLD DAEMON", "req-c20-0001").await;
        lab.running(&sid).await;
        let daemon = lab.pid("e03-ws", "tool.pid").await;
        let (_, a) = lab.post(&sid, "cancel", json!({})).await;
        lab.shows(&sid, "unverified stop", |v| {
            v["phase"] == "CANCEL_UNVERIFIED"
        })
        .await;
        if graceful {
            lab.signal(libc::SIGTERM);
            let _ = lab.h.executor.take().unwrap().wait().await;
        } else {
            lab.kill_executor().await;
        }
        kill(daemon);
        gone(daemon).await;
        std::fs::write(&boot, "boot-2\n").unwrap();
        lab.h.spawn_executor().await;
        let v = lab
            .shows(&sid, "ended by the boot", |v| v["phase"] == "CANCELLED")
            .await;
        assert!(!codes(&v).contains(&"WORKSPACE_HELD"), "{a} {v}");
        assert!(!lab.claimed(&sid).await);
        let _ = std::fs::remove_file(&boot);
    }
}

/// A stop of leftovers that did not end everything says so and changes nothing about the attempt,
/// also after it is looked up again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t21_leftovers_that_stay_do_not_rewrite_the_attempt() {
    let mut lab = lab_with(&[("AHQ_TEST_LEFTOVERS_STAY", "1")]).await;
    let sid = lab.create("HOLD TOOL DETACH", "req-c22-0001").await;
    lab.running(&sid).await;
    lab.kill_executor().await;
    lab.h.spawn_executor().await;
    // Settled: an action on a picture that is still changing is refused as stale.
    lab.shows(&sid, "leftovers, recorded as unresolved", |v| {
        actions(v).contains(&"stop_leftovers") && codes(v).contains(&"WORKSPACE_HELD")
    })
    .await;
    let (s, a) = lab.recover(&sid, "stop_leftovers").await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["outcome"]["result"], "SOME_LEFT", "{a}");
    assert!(!codes(&a).contains(&"DISPATCH_UNCONFIRMED"), "{a}");
    lab.recover(&sid, "check_again").await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(lab.continuity(&sid).await["phase"], "UNKNOWN");
}

/// What cannot be compared is not called unchanged, and a damaged record of the workspace is not
/// compared with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_large_files_and_a_damaged_snapshot() {
    let lab = lab().await;
    std::fs::write(lab.file("big.bin"), vec![1u8; 3 << 20]).unwrap();
    let sid = lab.create(ONE, "req-c23-0001").await;
    lab.completed(&sid).await;
    lab.shows(&sid, "completed", |v| {
        v["checkpoint"]["reason"] == "instruction_completed"
    })
    .await;
    assert_eq!(
        lab.continuity(&sid).await["workspace"]["status"],
        "undetermined"
    );
    std::fs::write(lab.file("big.bin"), vec![1u8; 5 << 20]).unwrap();
    assert_eq!(
        lab.continuity(&sid).await["workspace"]["status"],
        "external"
    );
    std::fs::remove_file(lab.file("big.bin")).unwrap();
    r2b_sql(&lab.h, "UPDATE workspace_snapshot SET files_json='{}';").await;
    assert_eq!(
        lab.continuity(&sid).await["workspace"]["status"],
        "undetermined"
    );
}
