//! AHQ-E04.05: the Resource Manager over HTTP, with real processes (SurrealDB, Executor, Control
//! Plane) and a fake runtime. T-numbers are those of the work order. Shortage is made with the
//! configured budget; nothing here uses up a real resource of the host.
//!
//! T01, T02 and the edges of T06-T10 are unit tests in `src/resources.rs`.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

/// Several harmless fake runtimes at once: only budgets hold them back.
const MANY: (&str, &str) = ("AHQ_UNSAFE_CONCURRENT_NATIVE", "1");

fn reasons(v: &Value) -> Vec<&str> {
    let all = v["admission"]["reasons"].as_array();
    all.into_iter()
        .flatten()
        .map(|r| r["code"].as_str().unwrap())
        .collect()
}

impl Lab {
    async fn resources(&self) -> Value {
        let (s, v) = self.h.call(&self.cookie, "GET", "/resources", None).await;
        assert_eq!(s, 200, "{v}");
        v
    }

    /// Sessions, attempts, commands and spawns so far.
    async fn traces(&self) -> [i64; 4] {
        [
            count_rows(&self.h, "agent_session").await,
            count_rows(&self.h, "execution_attempt").await,
            count_rows(&self.h, "command_intent").await,
            self.h.spawn_count() as i64,
        ]
    }

    async fn restart_executor_with(&mut self, env: &[(&'static str, &str)]) {
        self.kill_executor().await;
        self.h.executor_env = env.iter().map(|(k, v)| (*k, v.to_string())).collect();
        self.h.spawn_executor().await;
        self.link("responsive").await;
    }

    async fn attempt(&self, sid: &str) -> agent_hq_backend::session_store::AttemptOut {
        let j = r2a_journal(&self.h).await;
        j.list_attempts(sid).await.unwrap().pop().unwrap()
    }

    /// Reserved is what the open attempts hold, 100 each: no more and no less. Returns how many.
    async fn balance(&self) -> u64 {
        let j = r2a_journal(&self.h).await;
        let open = j.list_open_attempts().await.unwrap();
        let v = self.resources().await;
        let seen: Vec<_> = open.iter().map(|a| (&a.attempt_id, &a.phase)).collect();
        let n = open.len() as u64;
        assert_eq!(v["reserved"]["cpu_milli"], 100 * n, "{seen:?} {v}");
        assert_eq!(v["slots"]["held"], n, "{seen:?} {v}");
        n
    }

    async fn stop(&self, sid: &str) {
        let (s, v) = self.post(sid, "cancel", json!({})).await;
        assert_eq!(s, 200, "{v}");
        self.h
            .wait_session(&self.cookie, sid, "cancelled", 30)
            .await;
    }
}

/// T01 + T02, live: what is told about this host is what the kernel says, limits included, and what
/// the Executor did not say yet is not called zero.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t02_the_capacity_of_this_environment() {
    let mut lab = lab().await;
    let v = lab.resources().await;
    assert_eq!(v["freshness"], "fresh", "{v}");
    let text = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let info = text("/proc/meminfo");
    let line = info.lines().find(|l| l.starts_with("MemTotal")).unwrap();
    let kib: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    let c = &v["capacity"];
    assert_eq!(c["memory_bytes"]["host"], kib * 1024);
    // In a container with a limit the limit counts, not the machine.
    if let Ok(max) = text("/sys/fs/cgroup/memory.max").trim().parse::<u64>() {
        assert_eq!(c["memory_bytes"]["limit"], max, "{c}");
        assert_eq!(c["memory_bytes"]["effective"], max.min(kib * 1024), "{c}");
    }
    for r in ["cpu_milli", "memory_bytes", "pids"] {
        assert!(c[r]["effective"].as_u64() <= c[r]["host"].as_u64(), "{c}");
        assert!(c[r]["effective"].as_u64() > Some(0), "{c}");
    }
    assert_eq!(v["slots"], json!({"limit": 1, "held": 0, "unresolved": 0}));
    assert_eq!(v["enforcement"]["state"], "not_enforced");
    assert!(!v["enforcement"]["missing"].as_array().unwrap().is_empty());
    assert_eq!(v["containment"], "DEGRADED");
    assert_eq!(v["admission"]["decision"], "admitted");

    lab.kill_executor().await;
    lab.h.restart_server_sigkill().await;
    lab.link("disconnected").await;
    let v = lab.resources().await;
    assert_eq!(v["freshness"], "unknown", "{v}");
    for key in [
        "capacity",
        "policy",
        "admission",
        "enforcement",
        "containment",
    ] {
        assert_eq!(v[key], Value::Null, "{key}: {v}");
    }
    let (s, _, body) = raw(lab.h.port, "GET", "/resources", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 401, "{body}");
}

/// T03 + T19: the reservation is on record before anything is sent. The Executor is gone, so the
/// instruction never arrives anywhere; the reservation was made all the same, and is not kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_the_reservation_comes_before_the_dispatch() {
    let mut lab = lab().await;
    let policy = lab.resources().await["policy"].clone();
    lab.kill_executor().await;
    let (_, v) = lab.try_create(&lab.wid, ONE, "req-r03-0001").await;
    let j = r2a_journal(&lab.h).await;
    let sessions = j.list_agent_sessions("owner").await.unwrap();
    assert_eq!(sessions.len(), 1, "{v}");
    let a = lab.attempt(&sessions[0].sid).await;
    assert_eq!(json!(a.res_policy_rev), policy["revision"], "{v}");
    assert_eq!(json!(a.res_cpu_milli), policy["attempt"][0]);
    assert_eq!(json!(a.res_memory_bytes), policy["attempt"][1]);
    assert_eq!(json!(a.res_pids), policy["attempt"][2]);
    assert!(a.res_instance_id.starts_with("exi-"), "{a:?}");
    assert_eq!(lab.h.spawn_count(), 0);
}

/// T03, the other way round: nothing is known about the host yet. The instruction is kept as not sent
/// (E04.06) and without a reservation, and it is not sent before it has one, also not when there is
/// no room by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_nothing_is_sent_without_a_reservation() {
    let mut lab = lab().await;
    lab.kill_executor().await;
    lab.h.restart_server_sigkill().await;
    let sid = lab.create(ONE, "req-r3b-0001").await;
    assert_eq!(lab.attempt(&sid).await.res_policy_rev, "");
    lab.h.executor_env = vec![("AHQ_MIN_FREE_DISK_MB", "1000000000".into())];
    lab.h.spawn_executor().await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r3b-0001").await;
    assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    let a = lab.attempt(&sid).await;
    assert_eq!(
        (a.phase.as_str(), a.res_policy_rev.as_str()),
        ("REQUESTED", "")
    );
    assert_eq!(lab.h.spawn_count(), 0);
    lab.kill_executor().await;
    lab.h.executor_env.clear();
    lab.h.spawn_executor().await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r3b-0001").await;
    assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    let a = lab.attempt(&sid).await;
    assert!(
        a.res_policy_rev.starts_with("rp-") && a.res_pids > 0,
        "{a:?}"
    );
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
    assert_eq!(lab.h.spawn_count(), 1);
}

/// T04 + T05 + T08 + T11 + T19: ten at the same time, room for three. Three get in, seven are
/// refused with the reason and leave nothing. A repetition reserves nothing again. What ended gives
/// its share back, and somebody else gets it.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t04_t05_t08_t11_reservations_never_exceed_the_budget() {
    let lab = lab_with(&[
        MANY,
        ("AHQ_BUDGET_CPU_MILLI", "300"),
        ("AHQ_ATTEMPT_CPU_MILLI", "100"),
        ("AHQ_ATTEMPT_MEMORY_MB", "16"),
        ("AHQ_ATTEMPT_PIDS", "8"),
    ])
    .await;
    let before = lab.traces().await;
    let ids: Vec<String> = (0..10).map(|i| format!("req-r04-{i:04}")).collect();
    let calls = ids.iter().map(|id| lab.try_create(&lab.wid, HOLD, id));
    let answers = futures_util::future::join_all(calls).await;
    let mut started = Vec::new();
    for (id, (s, v)) in ids.iter().zip(&answers) {
        if *s == 201 {
            started.push((id, v["id"].as_str().unwrap()));
            continue;
        }
        assert_eq!((*s, code(v)), (409, "CAPACITY_INSUFFICIENT"), "{v}");
        assert_eq!(v["reason"], "CPU_CAPACITY_INSUFFICIENT");
        assert_eq!(v["admission"]["reasons"][0]["needed"], 100, "{v}");
        assert!(!v.to_string().contains("ses-"), "names a session: {v}");
    }
    assert_eq!(started.len(), 3, "{answers:?}");
    let after = lab.traces().await;
    assert_eq!([0, 1, 2, 3].map(|i| after[i] - before[i]), [3, 3, 3, 3]);
    let open = lab.balance().await;

    let (id, sid) = started[0];
    for _ in 0..3 {
        let (s, v) = lab.try_create(&lab.wid, HOLD, id).await;
        assert_eq!((s, &v["id"]), (200, &json!(sid)), "{v}");
    }
    assert_eq!(lab.traces().await, after);
    assert_eq!(lab.balance().await, open);

    lab.running(sid).await;
    lab.stop(sid).await;
    assert_eq!(lab.balance().await, open - 1);
    let v = lab.get(sid).await;
    assert_eq!(v["resources"]["reservation"]["state"], "released", "{v}");
    assert_eq!(v["resources"]["freshness"], "final");
    let refused = ids.iter().find(|i| started.iter().all(|(s, _)| s != i));
    let (s, v) = lab.try_create(&lab.wid, HOLD, refused.unwrap()).await;
    assert_eq!(s, 201, "the same id may be used again: {v}");
    assert_eq!(lab.balance().await, open);
}

/// T04, the finding: the Executor does not answer the question about its host in time. The budget is
/// known all the same, and nothing is given beyond it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_no_answer_is_no_way_around_the_budget() {
    let lab = lab_with(&[
        MANY,
        ("AHQ_BUDGET_CPU_MILLI", "100"),
        ("AHQ_ATTEMPT_CPU_MILLI", "100"),
        ("AHQ_ATTEMPT_MEMORY_MB", "16"),
        ("AHQ_ATTEMPT_PIDS", "8"),
    ])
    .await;
    let sid = lab.create(HOLD, "req-r4n-0001").await;
    lab.running(&sid).await;
    let before = lab.traces().await;
    lab.signal(libc::SIGSTOP);
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r4n-0002").await;
    assert_eq!((s, code(&v)), (409, "CAPACITY_INSUFFICIENT"), "{v}");
    assert_eq!(v["reason"], "CPU_CAPACITY_INSUFFICIENT");
    assert_eq!(lab.traces().await, before);
    lab.signal(libc::SIGCONT);
}

/// T04, what "200 instead of 300" was: one runtime of three has ended. Its share comes back, the
/// other two keep theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_a_runtime_that_ends_gives_back_its_own_share_only() {
    let lab = lab_with(&[
        MANY,
        ("AHQ_BUDGET_CPU_MILLI", "300"),
        ("AHQ_ATTEMPT_CPU_MILLI", "100"),
        ("AHQ_ATTEMPT_MEMORY_MB", "16"),
        ("AHQ_ATTEMPT_PIDS", "8"),
    ])
    .await;
    let mut sids = Vec::new();
    for id in ["req-r4e-0001", "req-r4e-0002", "req-r4e-0003"] {
        let sid = lab.create(HOLD, id).await;
        lab.running(&sid).await;
        sids.push(sid);
    }
    assert_eq!(lab.balance().await, 3);
    kill(lab.pid("e03-ws", "fake-server.pid").await);
    lab.h
        .wait_session(&lab.cookie, &sids[2], "failed", 30)
        .await;
    assert_eq!(lab.balance().await, 2);
    for sid in &sids[..2] {
        let v = lab.get(sid).await;
        assert_eq!(v["resources"]["reservation"]["state"], "held", "{v}");
    }
}

/// T04 for messages: two sessions that are idle, room for one execution.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t04_a_message_needs_room_too() {
    let lab = lab_with(&[
        MANY,
        ("AHQ_BUDGET_PIDS", "20"),
        ("AHQ_ATTEMPT_PIDS", "20"),
        ("AHQ_ATTEMPT_MEMORY_MB", "16"),
    ])
    .await;
    let mut sids = Vec::new();
    for id in ["req-r4m-0001", "req-r4m-0002"] {
        let sid = lab.create(ONE, id).await;
        lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
        sids.push(sid);
    }
    let (a, b) = tokio::join!(
        lab.say(&sids[0], HOLD, "req-r4m-0003"),
        lab.say(&sids[1], HOLD, "req-r4m-0004")
    );
    let refused: Vec<_> = [&a, &b].into_iter().filter(|(s, _)| *s != 201).collect();
    assert_eq!(refused.len(), 1, "{a:?} {b:?}");
    let v = &refused[0].1;
    assert_eq!((refused[0].0, code(v)), (409, "CAPACITY_INSUFFICIENT"));
    assert_eq!(v["reason"], "PID_CAPACITY_INSUFFICIENT");
    assert_eq!(count_rows(&lab.h, "execution_attempt").await, 3);
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T06 + T13: the slot is taken, by whom is not told; that holds across a restart of the Control
/// Plane, with the same reservation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t13_the_slot_and_a_control_plane_restart() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-r06-0001").await;
    lab.running(&sid).await;
    let before = lab.traces().await;
    let held = lab.resources().await;
    assert_eq!(
        held["slots"],
        json!({"limit": 1, "held": 1, "unresolved": 0})
    );
    assert_eq!(held["admission"]["decision"], "refused");
    let given = lab.get(&sid).await["resources"]["reservation"].clone();
    assert_eq!(given["state"], "held", "{given}");
    for restarted in [false, true] {
        if restarted {
            lab.h.restart_server_sigkill().await;
            lab.link("responsive").await;
        }
        let (s, v) = lab.try_create(&lab.wid, ONE, "req-r06-0002").await;
        assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
        assert_eq!(v["reason"], "EXECUTION_SLOT_EXHAUSTED", "{v}");
        assert_eq!(reasons(&v), ["EXECUTION_SLOT_EXHAUSTED"]);
        assert_eq!(lab.traces().await, before);
        let now = lab.resources().await;
        assert_eq!(now["reserved"], held["reserved"]);
        assert_eq!(now["slots"], held["slots"]);
        let v = lab.get(&sid).await;
        assert_eq!(v["resources"]["reservation"], given);
    }
    lab.stop(&sid).await;
    let v = lab.resources().await;
    assert_eq!(v["slots"]["held"], 0, "{v}");
    assert_eq!(v["reserved"]["memory_bytes"], 0);
    lab.create(ONE, "req-r06-0002").await;
}

/// T07 - T10 + T15 + T19: each shortage by itself, by name, and nothing is left of what was refused:
/// no session, no attempt, no command, no process. `required` without a delegated cgroup means that
/// nothing runs without limits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_t08_t09_t10_t15_t19_every_refusal_has_its_reason_and_leaves_nothing() {
    let mut lab = lab().await;
    let before = lab.traces().await;
    let cases: [(&[(&str, &str)], &str); 5] = [
        (
            &[
                ("AHQ_BUDGET_MEMORY_MB", "64"),
                ("AHQ_ATTEMPT_MEMORY_MB", "65"),
            ],
            "MEMORY_CAPACITY_INSUFFICIENT",
        ),
        (
            &[
                ("AHQ_BUDGET_CPU_MILLI", "500"),
                ("AHQ_ATTEMPT_CPU_MILLI", "501"),
            ],
            "CPU_CAPACITY_INSUFFICIENT",
        ),
        (
            &[("AHQ_BUDGET_PIDS", "50"), ("AHQ_ATTEMPT_PIDS", "51")],
            "PID_CAPACITY_INSUFFICIENT",
        ),
        (&[("AHQ_MIN_FREE_DISK_MB", "1000000000")], "DISK_PRESSURE"),
        (
            &[("AHQ_RESOURCE_ENFORCEMENT", "required")],
            "LIMITS_NOT_ENFORCEABLE",
        ),
    ];
    for (env, want) in cases {
        lab.restart_executor_with(env).await;
        let (s, v) = lab.try_create(&lab.wid, ONE, "req-r07-0001").await;
        assert_eq!((s, code(&v)), (409, "CAPACITY_INSUFFICIENT"), "{want}: {v}");
        assert_eq!(v["reason"], want, "{v}");
        assert!(reasons(&v).iter().all(|r| *r == want), "{v}");
        assert_eq!(lab.traces().await, before, "{want}");
        let told = lab.resources().await;
        assert_eq!(told["admission"]["decision"], "refused");
        assert!(reasons(&told).contains(&want), "{told}");
        assert_eq!(told["slots"]["held"], 0);
    }
    // Enough again: the very same request goes through.
    lab.restart_executor_with(&[]).await;
    let sid = lab.create(ONE, "req-r07-0001").await;
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
}

/// T12: nobody can tell what became of an execution. Its share stays taken, and that is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_an_unknown_end_keeps_its_reservation() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-r12-0001").await;
    lab.running(&sid).await;
    let held = lab.resources().await["reserved"].clone();
    let hold = lab.pid("e03-ws", "fake-server.pid").await;
    lab.kill_executor().await;
    kill(hold);
    gone(hold).await;
    for f in std::fs::read_dir(&lab.h.state_dir).unwrap() {
        let f = f.unwrap();
        let name = f.file_name().into_string().unwrap();
        if name.starts_with("ledger") || name.starts_with("epoch") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    lab.h.spawn_executor().await;
    lab.link("responsive").await;
    lab.see(&sid, "unknown", |l| l["runtime_state"] == "unverified")
        .await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r12-0002").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    assert_eq!(v["reason"], "UNRESOLVED_EXECUTION");
    let v = lab.resources().await;
    assert_eq!(v["slots"], json!({"limit": 1, "held": 1, "unresolved": 1}));
    assert_eq!(v["reserved"], held);
    let v = lab.get(&sid).await;
    assert_eq!(v["resources"]["reservation"]["state"], "held");
}

/// T14: the Executor crashes and a tool of its runtime lives on. Neither without an Executor nor
/// with the next one is there room, until nothing is left. Then the host is free; the session is
/// still not called ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t14_a_crash_of_the_executor_frees_nothing_by_itself() {
    let mut lab = lab().await;
    let sid = lab.create("HOLD TOOL DETACH", "req-r14-0001").await;
    lab.running(&sid).await;
    let held = lab.resources().await["reserved"].clone();
    let tool = lab.pid("e03-ws", "tool.pid").await;
    let before = lab.traces().await;
    lab.kill_executor().await;
    lab.link("disconnected").await;
    let v = lab.resources().await;
    assert_eq!(v["freshness"], "stale", "{v}");
    assert_eq!((&v["reserved"], &v["slots"]["held"]), (&held, &json!(1)));
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r14-0002").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    lab.h.spawn_executor().await;
    lab.link("responsive").await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-r14-0002").await;
    assert_eq!((s, code(&v)), (409, "RUNTIME_BUSY"), "{v}");
    assert_eq!(v["reason"], "UNRESOLVED_EXECUTION", "{v}");
    assert_eq!(lab.resources().await["reserved"], held);
    assert_eq!(lab.traces().await, before);

    kill(tool);
    gone(tool).await;
    let next = lab.create(ONE, "req-r14-0002").await;
    lab.h
        .wait_session(&lab.cookie, &next, "completed", 30)
        .await;
    let v = lab.get(&sid).await;
    let state = &v["resources"]["reservation"]["state"];
    assert_eq!(state, "released_without_end", "{v}");
    assert_ne!(v["lifecycle"]["runtime_state"], "ended");
}

/// T15: a start that does not get into its cgroup never becomes the program.
#[test]
fn t15_no_program_without_its_cgroup() {
    let dir = std::env::temp_dir().join(format!("ahq-r15-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mark = dir.join("ran");
    for place in [dir.join("nowhere"), dir.clone()] {
        let out = std::process::Command::new(bin_env("executor"))
            .args(["--ahq-enter-cgroup"])
            .args([&place, std::path::Path::new("/usr/bin/touch"), &mark])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(125), "{out:?}");
        assert!(!mark.exists(), "ran without limits");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// T17: two at the same time. What one uses is not in the numbers of the other, the sum is the sum,
/// and neither says how much was reserved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_usage_belongs_to_its_own_attempt() {
    let lab = lab_with(&[
        MANY,
        ("AHQ_ATTEMPT_MEMORY_MB", "64"),
        ("AHQ_ATTEMPT_PIDS", "32"),
        ("AHQ_RESOURCE_SAMPLE_MS", "1000"),
    ])
    .await;
    let other = lab.h.register_workspace(&lab.cookie, "other-ws").await;
    let alone = lab.create(HOLD, "req-r17-0001").await;
    let (s, v) = lab.try_create(&other, "HOLD TOOL", "req-r17-0002").await;
    assert_eq!(s, 201, "{v}");
    let with_tool = v["id"].as_str().unwrap().to_string();
    lab.pid("other-ws", "tool.pid").await;
    let usage = |sid: String| {
        let lab = &lab;
        async move {
            let v = lab.get(&sid).await["resources"].clone();
            (v["usage"]["cpu_milli"].is_u64()).then_some(v)
        }
    };
    let a = until("usage of the first", 20, || usage(alone.clone())).await;
    let b = until("usage of the second", 20, || usage(with_tool.clone())).await;
    assert_eq!(a["usage"]["source"], "proc", "{a}");
    assert_eq!(a["usage"]["processes"], 1, "{a}");
    assert!(b["usage"]["processes"].as_u64() >= Some(2), "{b}");
    assert_eq!(a["freshness"], "fresh");
    assert_eq!(a["usage"]["limits_enforced"], false);
    assert_eq!(a["usage"]["limits"]["memory_bytes"], 64 << 20);
    assert_eq!(a["usage"]["memory_peak_bytes"], Value::Null, "not measured");
    for v in [&a, &b] {
        let used = v["usage"]["memory_bytes"].as_u64().unwrap();
        assert!(used > 1 << 20 && used != 64 << 20, "{v}");
    }
    let v = lab.resources().await;
    let each = v["executions"].as_array().unwrap();
    assert_eq!(each.len(), 2, "{v}");
    let sum: u64 = each
        .iter()
        .map(|e| e["resources"]["usage"]["memory_bytes"].as_u64().unwrap())
        .sum();
    assert_eq!(v["used_by_executions"]["memory_bytes"], sum);
    assert_eq!(v["reserved"]["memory_bytes"], 128 << 20);

    // Somebody else sees the sums, and nobody's session.
    let cookie = r2c_other_login(&lab.h, "res-other").await;
    let (s, v) = lab.h.call(&cookie, "GET", "/resources", None).await;
    assert_eq!((s, &v["executions"]), (200, &json!([])), "{v}");
    assert_eq!(v["reserved"]["memory_bytes"], 128 << 20);
    assert!(!v.to_string().contains(&alone), "{v}");

    // The last word stays with the attempt.
    lab.stop(&with_tool).await;
    let v = lab.get(&with_tool).await["resources"].clone();
    assert_eq!(v["freshness"], "final", "{v}");
    assert!(v["usage"]["cpu_time_us"].as_u64() > Some(0), "{v}");
}

/// T18: the Executor hangs. The last numbers stay, with their time, and are called old; they do not
/// turn into zero, and they renew once it answers again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t18_old_numbers_are_called_old() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-r18-0001").await;
    lab.running(&sid).await;
    let before = lab.resources().await;
    assert_eq!(before["freshness"], "fresh");
    lab.signal(libc::SIGSTOP);
    lab.link("unresponsive").await;
    let v = lab.resources().await;
    assert_eq!(v["freshness"], "stale", "{v}");
    assert_eq!(v["executor"], "unresponsive");
    assert_eq!(
        v["capacity"]["memory_bytes"]["host"],
        before["capacity"]["memory_bytes"]["host"]
    );
    let old = v["measured_ms"].as_u64().unwrap();
    assert!(old <= agent_hq_backend::events::now_ms());
    assert_eq!(v["reserved"], before["reserved"]);
    lab.signal(libc::SIGCONT);
    lab.link("responsive").await;
    until("a new measurement", 10, || async {
        let v = lab.resources().await;
        (v["freshness"] == "fresh" && v["measured_ms"].as_u64() > Some(old)).then_some(())
    })
    .await;
}

/// A limit that makes no sense stops the Executor; it does not guess.
#[test]
fn a_policy_that_cannot_be_read_stops_the_start() {
    let out = std::process::Command::new(bin_env("executor"))
        .env("AHQ_ATTEMPT_MEMORY_MB", "a lot")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("AHQ_ATTEMPT_MEMORY_MB"), "{text}");
}
