//! AHQ-E04.10: quota-aware execution control, with real processes (SurrealDB, Executor, Control
//! Plane) and a fake runtime that reports provider failures the way OpenCode 2.5.1 does. No model,
//! no network, no quota is spent. T-numbers are those of the work order.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");
use agent_hq_backend::quota;

/// The first backoff of a failure that names no time.
const BACKOFF: u64 = 3000;

async fn quota_lab() -> Lab {
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_QUOTA_BACKOFF_MS", BACKOFF.to_string()));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    lab
}

impl Lab {
    async fn providers(&self, sid: &str) -> Vec<Value> {
        let path = format!("/sessions/{sid}/continuity");
        let (s, v) = self.h.call(&self.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{v}");
        v["provider"].as_array().cloned().unwrap_or_default()
    }

    /// The one thing known about the provider for this session.
    async fn provider(&self, sid: &str) -> Value {
        let all = self.providers(sid).await;
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }

    /// A session whose only instruction the provider turns down.
    async fn refused(&self, prompt: &str, crid: &str) -> String {
        let sid = self.create(prompt, crid).await;
        self.h.wait_session(&self.cookie, &sid, "failed", 40).await;
        sid
    }

    /// Accepted while the provider is held back.
    async fn queued(&self, prompt: &str, crid: &str, reason: &str) -> String {
        let (s, v) = self.try_create(&self.wid, prompt, crid).await;
        assert!([200, 201, 202].contains(&s), "{s} {v}");
        let sid = v["id"].as_str().unwrap().to_string();
        self.waits_for(&sid, &[reason]).await;
        sid
    }

    async fn quota_items(&self) -> Vec<Value> {
        let (s, v) = self.h.call(&self.cookie, "GET", "/attention", None).await;
        assert_eq!(s, 200, "{v}");
        let all = v["items"].as_array().unwrap().clone();
        all.into_iter()
            .filter(|i| i["kind"] == "quota" && i["active"] == true)
            .collect()
    }

    /// Nothing is reserved and no runtime was started for what only waits.
    async fn nothing_held(&self, sid: &str, spawns: u64) {
        let j = r2a_journal(&self.h).await;
        assert!(j.held_writers().await.unwrap().is_empty());
        let v = self.get(sid).await;
        assert_eq!(v["status"], "queued", "{v}");
        assert_eq!(self.h.spawn_count(), spawns);
    }
}

/// T01, T02, T03: what is not known is said so and holds nothing; a success makes it known.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t02_t03_unknown_until_observed_and_never_blocking_by_itself() {
    let lab = quota_lab().await;
    let sid = lab.create(ASK, "req-q01-0001").await;
    let p = lab.provider(&sid).await;
    assert_eq!(p["status"], "unknown", "{p}");
    assert_eq!(p["observed_ms"], Value::Null, "{p}");
    assert_eq!(p["retry_at_ms"], Value::Null, "{p}");
    // The runtime tells nothing about what is left of a subscription.
    assert_eq!(p["remaining"], "unsupported", "{p}");
    until("asking", 30, || async {
        let v = lab.get(&sid).await;
        v["pending_permissions"][0].is_object().then_some(())
    })
    .await;
    let v = lab.get(&sid).await;
    let rid = v["pending_permissions"][0]["id"].as_str().unwrap();
    let path = format!("permissions/{rid}/reply");
    lab.post(&sid, &path, json!({"decision": "once"})).await;
    lab.completed(&sid).await;
    let p = lab.provider(&sid).await;
    assert_eq!(p["status"], "available", "{p}");
    assert_eq!(p["model"], "fake/fake-model", "{p}");
    assert!(p["observed_ms"].as_i64().unwrap() > 0, "{p}");
    assert!(lab.quota_items().await.is_empty());
}

/// T04, T10, T12, T15, T16: a limit with a time holds the next instruction without reserving
/// anything, lets it go once after that time, asks nobody, and never repeats the one turned down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_t10_a_rate_limit_with_its_time() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:rate-limit:6000", "req-q04-0001").await;
    let p = lab.provider(&first).await;
    assert_eq!(p["status"], "rate_limited", "{p}");
    assert_eq!(p["retry_source"], "provider", "{p}");
    let wait = p["retry_at_ms"].as_i64().unwrap() - p["observed_ms"].as_i64().unwrap();
    assert_eq!(wait, 6000, "{p}");
    let next = lab
        .queued(ONE, "req-q04-0002", "PROVIDER_RATE_LIMITED")
        .await;
    lab.nothing_held(&next, 1).await;
    assert!(lab.quota_items().await.is_empty());
    lab.completed(&next).await;
    assert!(agent_hq_backend::events::now_ms() as i64 >= p["retry_at_ms"].as_i64().unwrap());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (2, 2));
    let v = lab.get(&first).await;
    assert_eq!(
        (
            v["status"].as_str(),
            v["attempts"].as_array().unwrap().len()
        ),
        (Some("failed"), 1)
    );
    assert_eq!(lab.provider(&next).await["status"], "available");
}

/// T05, T13: a limit without a time waits, then longer each time it happens again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_t13_a_rate_limit_without_a_time_backs_off() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:rate-limit", "req-q05-0001").await;
    let p = lab.provider(&first).await;
    assert_eq!(p["retry_source"], "backoff", "{p}");
    let wait = p["retry_at_ms"].as_i64().unwrap() - p["observed_ms"].as_i64().unwrap();
    assert_eq!(wait, BACKOFF as i64, "{p}");
    let second = lab
        .queued("PFAIL:rate-limit", "req-q05-0002", "PROVIDER_RATE_LIMITED")
        .await;
    let third = lab
        .queued(ONE, "req-q05-0003", "PROVIDER_RATE_LIMITED")
        .await;
    lab.h.wait_session(&lab.cookie, &second, "failed", 40).await;
    let p = lab.provider(&second).await;
    let wait = p["retry_at_ms"].as_i64().unwrap() - p["observed_ms"].as_i64().unwrap();
    assert_eq!(wait, 2 * BACKOFF as i64, "{p}");
    // No storm: nothing more is sent while it backs off.
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    lab.nothing_held(&third, 2).await;
    lab.completed(&third).await;
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T06, T13, T14, T15: an exhausted quota holds what would use it until somebody says so, asks once
/// however much waits, and nothing is sent to another model meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_t14_t15_an_exhausted_quota_needs_somebody() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:free-limit", "req-q06-0001").await;
    let p = lab.provider(&first).await;
    assert_eq!(p["status"], "exhausted", "{p}");
    assert_eq!(p["retry_at_ms"], Value::Null, "{p}");
    let one = lab
        .queued(ONE, "req-q06-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let two = lab
        .queued(ONE, "req-q06-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    tokio::time::sleep(Duration::from_millis(2 * BACKOFF)).await;
    lab.nothing_held(&one, 1).await;
    lab.nothing_held(&two, 1).await;
    let items = lab.quota_items().await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["actions"], json!(["retry_now"]), "{items:?}");
    // No model is ever chosen by HQ, so there is no other one to fall back to.
    assert!(!oc_log(&lab.h).contains("\"model\""), "{}", oc_log(&lab.h));
    // Another person can neither see nor answer it.
    let other = r2c_other_login(&lab.h, "mallory").await;
    let path = format!("/attention/{}/respond", items[0]["id"].as_str().unwrap());
    let act = json!({"action": "retry_now"});
    let (s, v) = lab.h.call(&other, "POST", &path, Some(&act)).await;
    assert_eq!(s, 403, "{v}");
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&act)).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&one).await;
    lab.completed(&two).await;
    assert_eq!(lab.h.spawn_count(), 3);
    assert!(lab.quota_items().await.is_empty());
}

/// T07: a refused login is for a person.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_authentication_needs_somebody() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:auth", "req-q07-0001").await;
    assert_eq!(lab.provider(&first).await["status"], "auth_required");
    let next = lab
        .queued(ONE, "req-q07-0002", "PROVIDER_AUTH_REQUIRED")
        .await;
    lab.nothing_held(&next, 1).await;
    assert_eq!(lab.quota_items().await.len(), 1);
    // Cancelling the queued instruction leaves nothing to ask about.
    let (s, v) = lab.post(&next, "cancel", json!({})).await;
    assert_eq!(s, 200, "{v}");
    until("nothing to answer", 20, || async {
        lab.quota_items().await.is_empty().then_some(())
    })
    .await;
}

/// T08: a provider that is down for a while is waited for, and nobody is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_a_provider_that_is_down_for_a_while() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:internal", "req-q08-0001").await;
    assert_eq!(
        lab.provider(&first).await["status"],
        "temporarily_unavailable"
    );
    let next = lab
        .queued(ONE, "req-q08-0002", "PROVIDER_UNAVAILABLE")
        .await;
    lab.nothing_held(&next, 1).await;
    assert!(lab.quota_items().await.is_empty());
    lab.completed(&next).await;
}

/// T09: a restart of the Control Plane forgets neither the limit nor what waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t09_a_restart_while_held() {
    let mut lab = quota_lab().await;
    lab.refused("PFAIL:quota", "req-q09-0001").await;
    let next = lab
        .queued(ONE, "req-q09-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let before = lab.get(&next).await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let after = lab.waits_for(&next, &["PROVIDER_QUOTA_EXHAUSTED"]).await;
    assert_eq!(after["queue"]["entry_id"], before["queue"]["entry_id"]);
    assert_eq!(after["queue"]["priority"], before["queue"]["priority"]);
    lab.nothing_held(&next, 1).await;
    assert_eq!(lab.quota_items().await.len(), 1);
}

/// T11: a limit on one model does not stop a session that is on another.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_another_model_is_not_blocked() {
    let lab = quota_lab().await;
    let alpha = lab
        .create(
            "MODEL=alpha Create A.txt containing exactly A_OK.",
            "req-q11-0001",
        )
        .await;
    lab.completed(&alpha).await;
    lab.refused("MODEL=beta PFAIL:quota", "req-q11-0002").await;
    // A new session would use the route that just ran out.
    let held = lab
        .queued(ONE, "req-q11-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let (s, v) = lab
        .say(
            &alpha,
            "Create B.txt containing exactly B_OK.",
            "req-q11-0004",
        )
        .await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    lab.completed(&alpha).await;
    assert!(lab.file_exists("B.txt"));
    assert_eq!(lab.get(&held).await["status"], "queued");
}

/// The runtime waiting on its own limit is shown as it is: still running, with the time it named,
/// and nothing is sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_a_runtime_that_waits_by_itself() {
    let lab = quota_lab().await;
    let sid = lab.create("PRETRY:3600000", "req-q17-0001").await;
    let p = until("the limit seen", 30, || async {
        let p = lab.providers(&sid).await.first().cloned()?;
        (p["status"] == "rate_limited").then_some(p)
    })
    .await;
    assert_eq!(p["retry_source"], "provider", "{p}");
    let wait = p["retry_at_ms"].as_i64().unwrap() - p["observed_ms"].as_i64().unwrap();
    assert_eq!(wait, 3_600_000, "{p}");
    assert_eq!(lab.get(&sid).await["status"], "running");
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (1, 1));
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert!([200, 202].contains(&s), "{s} {v}");
    lab.h.wait_session(&lab.cookie, &sid, "cancelled", 40).await;
}

fn said(model: &str, kind: &str, event: &str, observed_ms: i64) -> Option<quota::Limit> {
    let report = quota::Report {
        event_id: event.into(),
        error_type: kind.into(),
        observed_ms,
        ..quota::Report::default()
    };
    quota::Limit::after(None, model, event, &report, 100)
}

/// Two attempts report about one model, and an older report is read again and again: it never
/// takes the place of what was observed later.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_report_changes_nothing() {
    let lab = quota_lab().await;
    let j = r2a_journal(&lab.h).await;
    let status = || async {
        let all = j.limits().await.unwrap();
        all.iter()
            .find(|l| l.model == "p/m")
            .unwrap()
            .status
            .clone()
    };
    let put = |kind: &'static str, event: &'static str, at: i64| {
        let item = said("p/m", kind, event, at).unwrap();
        let j = &j;
        async move { j.put_limit(&item).await.unwrap() }
    };
    put("provider.quota", "e2", 2000).await;
    let host = agent_hq_backend::runtime::Source::default();
    j.limit_succeeded("p/m", "", &host, "owner", "a1", "e1", 1000)
        .await
        .unwrap();
    assert_eq!(status().await, "exhausted");
    put("provider.auth", "e0", 1000).await;
    assert_eq!(status().await, "exhausted");
    j.limit_succeeded("p/m", "", &host, "owner", "a2", "e4", 4000)
        .await
        .unwrap();
    put("provider.quota", "e3", 3500).await;
    assert_eq!(status().await, "available");
    put("provider.auth", "e5", 5000).await;
    assert_eq!(status().await, "auth_required");
}

/// What is known about a provider is extra: when it cannot be stored, the attempt still ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_that_cannot_be_stored_does_not_keep_the_attempt_open() {
    let lab = quota_lab().await;
    r2b_sql(
        &lab.h,
        "DEFINE EVENT boom ON quota_limit WHEN true THEN { THROW 'injected' };",
    )
    .await;
    lab.refused("PFAIL:quota", "req-q20-0001").await;
}

/// The model of a session is the one that answered last, not the one that answered first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_follows_the_model_it_is_on() {
    let lab = quota_lab().await;
    let sid = lab
        .create(
            "MODEL=alpha Create A.txt containing exactly A_OK.",
            "req-q21-0001",
        )
        .await;
    lab.completed(&sid).await;
    let (s, v) = lab
        .say(
            &sid,
            "MODEL=beta Create B.txt containing exactly B_OK.",
            "req-q21-0002",
        )
        .await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    lab.completed(&sid).await;
    until("beta shown", 20, || async {
        (lab.provider(&sid).await["model"] == "fake/beta").then_some(())
    })
    .await;
}

/// A quota that turns out to be a refused login is told as that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_reason_is_asked_again() {
    let lab = quota_lab().await;
    lab.refused("PFAIL:quota", "req-q22-0001").await;
    lab.queued(ONE, "req-q22-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let asked = |code: &'static str| {
        let lab = &lab;
        async move {
            until(code, 30, || async {
                let items = lab.quota_items().await;
                (items.len() == 1 && items[0].to_string().contains(code)).then_some(())
            })
            .await
        }
    };
    asked("PROVIDER_QUOTA_EXHAUSTED").await;
    let j = r2a_journal(&lab.h).await;
    let now = agent_hq_backend::events::now_ms() as i64;
    let item = said("fake/fake-model", "provider.auth", "e-auth", now).unwrap();
    let mut item = item;
    let known = j.limits().await.unwrap();
    item.routes = known
        .iter()
        .flat_map(|l| l.routes.clone())
        .collect::<Vec<_>>();
    j.put_limit(&item).await.unwrap();
    asked("PROVIDER_AUTH_REQUIRED").await;
}

/// An Executor whose runtime reads its configuration from a home of the test.
async fn lab_with_home() -> (Lab, std::path::PathBuf) {
    let mut lab = quota_lab().await;
    let home = lab.h.workspace_root.parent().unwrap().join("oc-home");
    std::fs::create_dir_all(home.join(".config/opencode")).unwrap();
    lab.h
        .executor_env
        .push(("HOME", home.to_string_lossy().into_owned()));
    let mut child = lab.h.executor.take().unwrap();
    let _ = child.kill().await;
    lab.h.spawn_executor().await;
    (lab, home)
}

/// E04.10 closure: what ran out under the old default model does not hold work that the runtime
/// would now start on another one. The configuration says whether the default is still the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_default_model_is_not_held_by_the_old_one() {
    let (lab, home) = lab_with_home().await;
    lab.refused("PFAIL:quota", "req-q30-0001").await;
    let held = lab
        .queued(ONE, "req-q30-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(lab.get(&held).await["status"], "queued");
    std::fs::write(
        home.join(".config/opencode/opencode.json"),
        r#"{"model":"fake/other"}"#,
    )
    .unwrap();
    lab.completed(&held).await;
}

/// The same for a workspace that chooses its own model; the others keep theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workspace_with_its_own_model_is_not_held_by_another() {
    let (lab, _) = lab_with_home().await;
    let other = lab.workspace("ws-own").await;
    std::fs::write(
        lab.h.workspace_root.join("ws-own/opencode.json"),
        r#"{"model":"fake/other"}"#,
    )
    .unwrap();
    lab.refused("PFAIL:quota", "req-q31-0001").await;
    lab.queued(ONE, "req-q31-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let (s, v) = lab.try_create(&other, ONE, "req-q31-0003").await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    lab.completed(v["id"].as_str().unwrap()).await;
}

/// E04.10 closure: cancelling what waited first opens no second request for the same problem.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_the_first_in_line_keeps_the_same_item() {
    let lab = quota_lab().await;
    lab.refused("PFAIL:quota", "req-q32-0001").await;
    let first = lab
        .queued(ONE, "req-q32-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let second = lab
        .queued(ONE, "req-q32-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = until("asked", 30, || async {
        lab.quota_items().await.first().cloned()
    })
    .await;
    let id = item["id"].as_str().unwrap().to_string();
    let path = format!("/attention/{id}/acknowledge");
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", &path, Some(&json!({})))
        .await;
    assert_eq!(s, 200, "{v}");
    let (s, v) = lab.post(&first, "cancel", json!({})).await;
    assert!([200, 202].contains(&s), "{s} {v}");
    until("moved to the next one", 30, || async {
        let items = lab.quota_items().await;
        (items.len() == 1 && items[0]["session_id"] == second.as_str()).then_some(())
    })
    .await;
    let now = lab.quota_items().await[0].clone();
    assert_eq!(now["id"], id.as_str(), "{now}");
    assert_eq!(now["state"], "ACKNOWLEDGED", "{now}");
}

/// A hold that runs out while the queue is being looked at must not let a later instruction pass
/// the one in front of it. The pause makes that moment certain instead of a matter of host load.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hold_ending_during_a_round_keeps_the_order() {
    // A longer backoff, so that both instructions are surely queued while it still holds.
    const HELD: u64 = 8000;
    let mut lab = quota_lab().await;
    lab.h
        .server_env
        .retain(|(k, _)| *k != "AHQ_QUOTA_BACKOFF_MS");
    lab.h
        .server_env
        .push(("AHQ_QUOTA_BACKOFF_MS", HELD.to_string()));
    lab.h.server_env.push((
        "AHQ_TEST_PAUSE_AFTER_PROVIDER_HOLD_MS",
        (HELD + 1000).to_string(),
    ));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    lab.refused("PFAIL:rate-limit", "req-order-0001").await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-order-0002").await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    let second = v["id"].as_str().unwrap().to_string();
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-order-0003").await;
    assert!([200, 201, 202].contains(&s), "{s} {v}");
    let third = v["id"].as_str().unwrap().to_string();
    lab.completed(&second).await;
    lab.completed(&third).await;
    let started = |v: &Value| v["attempts"][0]["started_ms"].as_i64().unwrap();
    let (b, c) = (lab.get(&second).await, lab.get(&third).await);
    assert!(started(&b) < started(&c), "the third passed the second");
}

// ------------------------------------------------------------- E05 batch 4.0: accounts and quota

/// Another account with its own folder.
struct Other {
    cookie: String,
    wid: String,
}

impl Lab {
    async fn other(&self, principal: &str, folder: &str) -> Other {
        std::fs::create_dir_all(self.h.workspace_root.join(folder)).unwrap();
        let cookie = r2c_other_login(&self.h, principal).await;
        let wid = self.h.register_workspace(&cookie, folder).await;
        Other { cookie, wid }
    }

    /// The operator says these folders have provider keys that are their own.
    async fn independent(&mut self, folders: &str) {
        self.h
            .executor_env
            .push(("AHQ_INDEPENDENT_WORKSPACES", folders.to_string()));
        self.kill_executor().await;
        self.h.spawn_executor().await;
    }

    /// The folder names a provider key of its own in its OpenCode configuration.
    fn own_key(&self, folder: &str, key: &str) {
        let dir = self.h.workspace_root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let config = json!({"provider": {"fake": {"options": {"apiKey": key}}}});
        std::fs::write(dir.join("opencode.json"), config.to_string()).unwrap();
    }

    async fn start(&self, o: &Other, prompt: &str, crid: &str) -> String {
        let body = json!({"workspace_id": o.wid, "prompt": prompt, "client_request_id": crid});
        let (s, v) = self
            .h
            .call(&o.cookie, "POST", "/sessions", Some(&body))
            .await;
        assert!([200, 201, 202].contains(&s), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn tell(&self, o: &Other, sid: &str, prompt: &str, crid: &str) {
        let body = json!({"prompt": prompt, "client_request_id": crid});
        let path = format!("/sessions/{sid}/messages");
        let (s, v) = self.h.call(&o.cookie, "POST", &path, Some(&body)).await;
        assert!([200, 201, 202].contains(&s), "{s} {v}");
    }

    async fn read(&self, cookie: &str, path: &str) -> (u16, Value) {
        self.h.call(cookie, "GET", path, None).await
    }

    async fn waits_for_of(&self, cookie: &str, sid: &str, reason: &str) {
        let path = format!("/sessions/{sid}");
        until("the reason in the queue", 30, || async {
            let (_, v) = self.read(cookie, &path).await;
            (v["status"] == "queued" && why(&v) == [reason]).then_some(())
        })
        .await;
    }

    /// The id of the active quota item of an account.
    async fn item_of(&self, cookie: &str) -> String {
        until("the quota item", 30, || async {
            let (_, v) = self.read(cookie, "/attention").await;
            v["items"]
                .as_array()?
                .iter()
                .find(|i| i["kind"] == "quota" && i["active"] == true)
                .map(|i| i["id"].as_str().unwrap().to_string())
        })
        .await
    }

    async fn retry(&self, cookie: &str, item: &str) -> (u16, Value) {
        let path = format!("/attention/{item}/respond");
        self.h
            .call(cookie, "POST", &path, Some(&json!({"action": "retry_now"})))
            .await
    }
}

/// T01-T03: what the provider said about the work of one account reaches no other one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t03_what_one_account_was_told_stays_with_it() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b01-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    let mine = lab
        .refused("PFAIL:free-limit PMSG=private-of-a", "req-b01-0002")
        .await;
    let p = lab.provider(&mine).await;
    assert_eq!(p["reason"], "synthetic private-of-a", "{p}");

    let paths = [
        "/sessions".to_string(),
        format!("/sessions/{theirs}"),
        format!("/sessions/{theirs}/continuity"),
        format!("/sessions/{theirs}/commands"),
        "/attention".to_string(),
        "/resources".to_string(),
    ];
    for path in &paths {
        let (_, v) = lab.read(&b.cookie, path).await;
        let text = v.to_string();
        assert!(!text.contains("private-of-a"), "{path}: {text}");
        assert!(!text.contains(&mine), "{path}: {text}");
    }
    // The shared service is still said to be refusing, without anything of the other account.
    let (_, v) = lab
        .read(&b.cookie, &format!("/sessions/{theirs}/continuity"))
        .await;
    let p = &v["provider"][0];
    assert_eq!(
        (&p["status"], &p["holds"]),
        (&json!("exhausted"), &json!(true)),
        "{p}"
    );
    for field in ["reason", "error_type", "observed_ms"] {
        assert_eq!(p[field], Value::Null, "{field}: {p}");
    }
    // Which key and service a folder uses stays between the Executor and the Control Plane.
    let execution = lab.get(&mine).await["attempts"][0]["executor_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (s, v) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!("/executions/{execution}"),
            None,
        )
        .await;
    assert_eq!(s, 200, "{v}");
    assert!(v["driver"].is_object(), "{v}");
    assert_eq!(v["driver"]["sources"], Value::Null, "{v}");
    assert_eq!(v["driver"]["route"], Value::Null, "{v}");
    // Nor by asking for the other account's session itself.
    for path in ["", "/continuity", "/commands"] {
        let (s, v) = lab
            .read(&b.cookie, &format!("/sessions/{mine}{path}"))
            .await;
        assert!(s == 403 || s == 404, "{path}: {s} {v}");
        assert!(!v.to_string().contains("private-of-a"), "{v}");
    }
}

/// T05: the same model with a key of its own is another allowance.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_independent_keys_do_not_hold_each_other() {
    let mut lab = quota_lab().await;
    lab.independent("e03-ws,b-ws").await;
    lab.own_key("e03-ws", "key-of-a");
    lab.own_key("b-ws", "key-of-b");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b05-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.refused("PFAIL:free-limit", "req-b05-0002").await;
    let held = lab
        .queued(ONE, "req-b05-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    lab.tell(&b, &theirs, ONE, "req-b05-0004").await;
    until("their instruction runs", 30, || async {
        let (_, v) = lab.read(&b.cookie, &format!("/sessions/{theirs}")).await;
        (v["status"] == "completed" && v["attempts"].as_array()?.len() == 2).then_some(())
    })
    .await;
    let (_, v) = lab
        .read(&b.cookie, &format!("/sessions/{theirs}/continuity"))
        .await;
    assert_eq!(v["provider"][0]["holds"], json!(false), "{v}");
    assert_eq!(lab.get(&held).await["status"], "queued");
}

/// T06: two folders that name the same key share its allowance.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_the_same_key_is_one_allowance() {
    let lab = quota_lab().await;
    lab.own_key("e03-ws", "key-of-both");
    lab.own_key("b-ws", "key-of-both");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b06-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.refused("PFAIL:free-limit", "req-b06-0002").await;
    lab.tell(&b, &theirs, ONE, "req-b06-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let new = lab.start(&b, ONE, "req-b06-0004").await;
    lab.waits_for_of(&b.cookie, &new, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    assert_eq!(lab.h.spawn_count(), 2);
}

/// T07: "try again" from two accounts at once sends one instruction, not two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_two_accounts_try_again_at_once() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    lab.refused("PFAIL:free-limit", "req-b07-0001").await;
    lab.queued("HOLD t07-a", "req-b07-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let theirs = lab.start(&b, "HOLD t07-b", "req-b07-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let (mine_item, their_item) = (lab.item_of(&lab.cookie).await, lab.item_of(&b.cookie).await);
    let (one, two) = tokio::join!(
        lab.retry(&lab.cookie, &mine_item),
        lab.retry(&b.cookie, &their_item)
    );
    let mut got = [one.0, two.0];
    got.sort();
    assert_eq!(got, [200, 409], "{} {}", one.1, two.1);
    let refused = if one.0 == 409 { &one.1 } else { &two.1 };
    assert_eq!(code(refused), "PROBE_UNDER_WAY", "{refused}");
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    assert_eq!(lab.h.spawn_count(), 2);
}

/// T07/T12: a trial the provider turns down opens nothing; one it answers opens the model for
/// everybody who shares it. No account needs to cancel anything for another one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trial_decides_for_those_who_share_the_allowance() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    lab.refused("PFAIL:free-limit", "req-b12-0001").await;
    lab.queued(
        "PFAIL:free-limit",
        "req-b12-0002",
        "PROVIDER_QUOTA_EXHAUSTED",
    )
    .await;
    let later = lab
        .queued(ONE, "req-b12-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let theirs = lab.start(&b, ONE, "req-b12-0004").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;

    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    until("the trial ran", 30, || async {
        (lab.h.spawn_count() == 2).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    assert_eq!(lab.h.spawn_count(), 2, "nothing else was let go");
    assert_eq!(lab.get(&later).await["status"], "queued");

    // The other account's own trial is answered: the hold ends for both.
    let item = lab.item_of(&b.cookie).await;
    let (s, v) = lab.retry(&b.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.completed(&later).await;
    assert_eq!(lab.h.spawn_count(), 4);
    assert!(!oc_log(&lab.h).contains("\"model\""), "{}", oc_log(&lab.h));
}

/// T08: a revoked account with queued work keeps nobody waiting, and its work never runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_a_revoked_account_keeps_nobody_waiting() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    lab.refused("PFAIL:free-limit", "req-b08-0001").await;
    let theirs = lab.start(&b, ONE, "req-b08-0002").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let mine = lab
        .queued(ONE, "req-b08-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    // It had a trial pending when it was revoked.
    let item = lab.item_of(&b.cookie).await;
    let gone = json!({"principal": "mallory"});
    let (s, v) = lab
        .h
        .call(&b.cookie, "POST", "/admin/revoke", Some(&gone))
        .await;
    assert_eq!(s, 200, "{v}");
    let (s, _) = lab.retry(&b.cookie, &item).await;
    assert!(s == 401 || s == 403, "{s}");
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&mine).await;
    assert_eq!(lab.h.spawn_count(), 2);
}

/// T09: a restart of the Control Plane forgets neither the hold nor who may see what.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t09_a_restart_keeps_the_hold_and_the_separation() {
    let mut lab = quota_lab().await;
    lab.independent("e03-ws,b-ws").await;
    lab.own_key("e03-ws", "key-of-a");
    lab.own_key("b-ws", "key-of-b");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b09-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.refused("PFAIL:quota PMSG=private-of-a", "req-b09-0002")
        .await;
    let held = lab
        .queued(ONE, "req-b09-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    assert_eq!(lab.get(&held).await["status"], "queued");
    assert_eq!(lab.h.spawn_count(), 2);
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&held).await;
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T10: while the provider has not answered the trial, nothing more is tried; a trial that ends
/// without an answer proves nothing, and the hold stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_a_trial_without_an_answer() {
    let lab = quota_lab().await;
    lab.refused("PFAIL:free-limit", "req-b10-0001").await;
    let trial = lab
        .queued("HOLD t10", "req-b10-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let next = lab
        .queued(ONE, "req-b10-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.h.wait_session(&lab.cookie, &trial, "running", 40).await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!((s, code(&v)), (409, "PROBE_UNDER_WAY"), "{v}");
    let (s, v) = lab.post(&trial, "cancel", json!({})).await;
    assert!(s == 200 || s == 202, "{v}");
    lab.h
        .wait_session(&lab.cookie, &trial, "cancelled", 40)
        .await;
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    assert_eq!(lab.get(&next).await["status"], "queued");
    assert_eq!(lab.h.spawn_count(), 2);
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&next).await;
    assert_eq!(lab.h.spawn_count(), 3);
}

/// T11: the number the person agreed to is no longer true: nothing is sent. Only the caller's own
/// sessions are counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_another_number_than_was_agreed_to() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    lab.refused("PFAIL:free-limit", "req-b11-0001").await;
    lab.queued(ONE, "req-b11-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    lab.queued(ONE, "req-b11-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let theirs = lab.start(&b, ONE, "req-b11-0004").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    // Nor is the number of another account's sessions told by the room there is.
    let (_, v) = lab.read(&b.cookie, "/resources").await;
    assert_eq!(v["queue"]["waiting"], json!(1), "{v}");
    let (s, v) = lab.read(&lab.cookie, &format!("/attention/{item}")).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        v["impact"],
        json!({"model": "fake/fake-model", "sessions": 2}),
        "{v}"
    );
    let path = format!("/attention/{item}/respond");
    let act = json!({"action": "retry_now", "affected": 1});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&act)).await;
    assert_eq!((s, code(&v)), (409, "IMPACT_CHANGED"), "{v}");
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    assert_eq!(lab.h.spawn_count(), 1);
}

/// A key written into a folder is nobody's word that it is another allowance: the shared hold stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_nobody_vouched_for_does_not_escape_the_shared_hold() {
    let lab = quota_lab().await;
    lab.own_key("b-ws", "made-up");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b13-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.refused("PFAIL:free-limit", "req-b13-0002").await;
    lab.tell(&b, &theirs, ONE, "req-b13-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    assert_eq!(lab.h.spawn_count(), 2);
}

/// What such a key runs into is its own: a bad one in one folder holds nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bad_key_in_one_folder_holds_nobody_else() {
    let lab = quota_lab().await;
    lab.own_key("b-ws", "made-up");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b14-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    let mine = lab.create(ONE, "req-b14-0002").await;
    lab.completed(&mine).await;
    lab.tell(&b, &theirs, "PFAIL:auth", "req-b14-0003").await;
    lab.h.wait_session(&b.cookie, &theirs, "failed", 40).await;
    let (s, v) = lab.say(&mine, ONE, "req-b14-0004").await;
    assert_eq!(s, 201, "{v}");
    lab.completed(&mine).await;
}

/// A vouched folder that names the key the Executor itself runs with is still the shared one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosts_own_key_under_another_name_is_still_the_hosts() {
    let mut lab = quota_lab().await;
    lab.h
        .executor_env
        .push(("PROVIDER_KEY_OF_THE_HOST", "the-host-key".to_string()));
    lab.independent("b-ws").await;
    lab.own_key("b-ws", "{env:PROVIDER_KEY_OF_THE_HOST}");
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b15-0001").await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 40)
        .await;
    lab.refused("PFAIL:free-limit", "req-b15-0002").await;
    lab.tell(&b, &theirs, ONE, "req-b15-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
}

/// A trial that is only told to slow down has not shown that the allowance is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trial_that_is_rate_limited_does_not_open_an_exhausted_hold() {
    let lab = quota_lab().await;
    let first = lab.refused("PFAIL:free-limit", "req-b16-0001").await;
    lab.queued(
        "PFAIL:rate-limit",
        "req-b16-0002",
        "PROVIDER_QUOTA_EXHAUSTED",
    )
    .await;
    let next = lab
        .queued(ONE, "req-b16-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    until("the trial ran", 30, || async {
        (lab.h.spawn_count() == 2).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(3 * BACKOFF)).await;
    assert_eq!(lab.h.spawn_count(), 2);
    assert_eq!(lab.get(&next).await["status"], "queued");
    assert_eq!(lab.provider(&first).await["status"], "exhausted");
}

/// A trial whose end can never be told does not stand in the way of the next one for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trial_lost_with_its_executor_does_not_block_the_next() {
    let mut lab = quota_lab().await;
    lab.refused("PFAIL:free-limit", "req-b17-0001").await;
    let trial = lab
        .queued("HOLD b17", "req-b17-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-b17-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.h.wait_session(&lab.cookie, &trial, "running", 40).await;
    lab.kill_executor().await;
    lab.h.spawn_executor().await;
    lab.h.wait_session(&lab.cookie, &trial, "unknown", 60).await;
    let item = lab.item_of(&b.cookie).await;
    until("their trial is taken", 60, || async {
        (lab.retry(&b.cookie, &item).await.0 == 200).then_some(())
    })
    .await;
    lab.h
        .wait_session(&b.cookie, &theirs, "completed", 60)
        .await;
}

/// The room there is is told without the number of what other accounts run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_room_does_not_count_the_work_of_others_for_you() {
    let lab = quota_lab().await;
    let b = lab.other("mallory", "b-ws").await;
    let mine = lab.create("HOLD b18", "req-b18-0001").await;
    lab.running(&mine).await;
    let (_, v) = lab.read(&b.cookie, "/resources").await;
    assert_eq!(v["slots"]["held"], json!(0), "{v}");
    assert_eq!(v["slots"]["elsewhere"], json!(true), "{v}");
    assert_eq!(v["reserved"]["memory_bytes"], json!(0), "{v}");
    let (_, v) = lab.read(&lab.cookie, "/resources").await;
    assert_eq!(v["slots"]["held"], json!(1), "{v}");
    assert_eq!(v["slots"]["elsewhere"], json!(false), "{v}");
}

/// The home of the Executor's runtime has a configuration that changes nothing about the model.
fn harmless_change(home: &std::path::Path) {
    let file = home.join(".config/opencode/opencode.json");
    std::fs::write(file, r#"{"theme":"another"}"#).unwrap();
}

/// 4.0.1 T01, T02, T03, T09: a configuration that changes, without naming another model, proves no
/// other allowance: neither what already waits nor a new session gets past the hold, also after a
/// restart of the Control Plane.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_configuration_does_not_open_the_hold() {
    let (mut lab, home) = lab_with_home().await;
    lab.refused("PFAIL:quota", "req-m30-0001").await;
    let waiting = lab
        .queued(ONE, "req-m30-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    harmless_change(&home);
    let new = lab
        .queued(ONE, "req-m30-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let after = lab
        .queued(ONE, "req-m30-0004", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    for sid in [&waiting, &new, &after] {
        assert_eq!(lab.get(sid).await["status"], "queued");
    }
    assert_eq!(lab.h.spawn_count(), 1);
}

/// 4.0.1: a configuration that names the held model is held, under whatever else it says.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_configuration_that_names_the_held_model_is_held() {
    let (lab, home) = lab_with_home().await;
    lab.refused("PFAIL:quota", "req-m31-0001").await;
    let file = home.join(".config/opencode/opencode.json");
    std::fs::write(file, r#"{"model":"fake/fake-model","theme":"x"}"#).unwrap();
    lab.queued(ONE, "req-m31-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    assert_eq!(lab.h.spawn_count(), 1);
}

/// 4.0.1: where nobody can say which model a changed configuration chooses, one trial of the
/// caller finds out; its answer opens the way for the others, and nothing runs twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trial_settles_an_unknown_default() {
    let (lab, home) = lab_with_home().await;
    lab.refused("PFAIL:quota", "req-m32-0001").await;
    harmless_change(&home);
    let first = lab
        .queued(ONE, "req-m32-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let second = lab
        .queued(ONE, "req-m32-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&first).await;
    lab.completed(&second).await;
    assert_eq!(lab.h.spawn_count(), 3);
}

/// 4.0.1 T04: the health of the service says nothing of what accounts do with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn health_counts_no_account() {
    let lab = lab().await;
    let other = lab.other("mallory", "b-ws").await;
    let (s, v) = lab.read("", "/healthz").await;
    assert_eq!(s, 200, "{v}");
    let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["journal", "service", "status"], "{v}");
    let (s, v) = lab.read("", "/diagnostics").await;
    assert_eq!(s, 401, "{v}");
    let (s, v) = lab.read(&other.cookie, "/diagnostics").await;
    assert_eq!(s, 403, "{v}");
    assert!(v.get("active_subscribers").is_none(), "{v}");
    let (s, v) = lab.read(&lab.cookie, "/diagnostics").await;
    assert_eq!(s, 200, "{v}");
    assert!(v["active_subscribers"].is_u64(), "{v}");
    assert!(v["dropped_queue_items_total"].is_u64(), "{v}");
}

/// 4.0.1 T05-T07, T09: two accounts, each with its own line. The position told is the one among
/// the caller's own; the order of what runs stays the one of everybody.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_account_counts_its_own_line() {
    let lab = lab().await;
    let other = lab.other("mallory", "b-ws").await;
    let wc = lab.workspace("ws-c").await;
    std::fs::create_dir_all(lab.h.workspace_root.join("d-ws")).unwrap();
    let wd = Other {
        cookie: other.cookie.clone(),
        wid: lab.h.register_workspace(&other.cookie, "d-ws").await,
    };
    let running = lab.create(HOLD, "req-p01-0001").await;
    lab.running(&running).await;
    let b1 = lab.start(&other, "HOLD b1", "req-p01-0002").await;
    let (s, v) = lab.try_create(&wc, "HOLD a1", "req-p01-0003").await;
    assert!([200, 202].contains(&s), "{s} {v}");
    let a1 = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["queue"]["position"], 1, "{v}");
    let b2 = lab.start(&wd, "HOLD b2", "req-p01-0004").await;

    for (cookie, sid, position) in [
        (&other.cookie, &b1, 1),
        (&lab.cookie, &a1, 1),
        (&other.cookie, &b2, 2),
    ] {
        let (_, v) = lab.read(cookie, &format!("/sessions/{sid}")).await;
        assert_eq!(v["queue"]["position"], position, "{v}");
        let (_, list) = lab.read(cookie, "/sessions").await;
        let all = list["sessions"].as_array().unwrap();
        let row = all.iter().find(|s| s["id"] == sid.as_str()).unwrap();
        assert_eq!(row["queue"]["position"], position, "{row}");
    }

    // First come, first served, whoever it is.
    let path = format!("/sessions/{running}/cancel");
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", &path, Some(&json!({})))
        .await;
    assert!([200, 202].contains(&s), "{s} {v}");
    lab.h.wait_session(&other.cookie, &b1, "running", 40).await;
    assert_eq!(lab.get(&a1).await["status"], "queued");
    let path = format!("/sessions/{b1}/cancel");
    let (s, v) = lab
        .h
        .call(&other.cookie, "POST", &path, Some(&json!({})))
        .await;
    assert!([200, 202].contains(&s), "{s} {v}");
    lab.running(&a1).await;
    let (_, v) = lab.read(&other.cookie, &format!("/sessions/{b2}")).await;
    assert_eq!(
        (&v["status"], &v["queue"]["position"]),
        (&json!("queued"), &json!(1)),
        "{v}"
    );
    assert_eq!(lab.h.spawn_count(), 3);
}

/// Review B4: a trial whose Executor came back without the ledger that knew of it can never be
/// told; it does not stand in the way of the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trial_lost_with_the_ledger_does_not_block_the_next() {
    let mut lab = quota_lab().await;
    lab.refused("PFAIL:free-limit", "req-r40-0001").await;
    let trial = lab
        .queued("HOLD r40", "req-r40-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let b = lab.other("mallory", "b-ws").await;
    let theirs = lab.start(&b, ONE, "req-r40-0003").await;
    lab.waits_for_of(&b.cookie, &theirs, "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let item = lab.item_of(&lab.cookie).await;
    let (s, v) = lab.retry(&lab.cookie, &item).await;
    assert_eq!(s, 200, "{v}");
    lab.h.wait_session(&lab.cookie, &trial, "running", 40).await;
    lab.kill_executor().await;
    std::fs::remove_file(lab.h.state_dir.join("ledger.jsonl")).unwrap();
    lab.h.spawn_executor().await;
    lab.h.wait_session(&lab.cookie, &trial, "unknown", 60).await;
    let item = lab.item_of(&b.cookie).await;
    until("their trial is taken", 30, || async {
        (lab.retry(&b.cookie, &item).await.0 == 200).then_some(())
    })
    .await;
}

fn limit(status: &str, credential: &str, endpoint: &str, principal: &str) -> quota::Limit {
    quota::Limit {
        model: "p/m".into(),
        status: status.into(),
        credential: credential.into(),
        endpoint: endpoint.into(),
        principal: principal.into(),
        ..quota::Limit::default()
    }
}

fn after(before: &quota::Limit, kind: &str, retry: Option<i64>, next: Option<i64>) -> quota::Limit {
    let report = quota::Report {
        event_id: format!("e-{kind}"),
        error_type: kind.into(),
        retry_after_ms: retry,
        next_retry_ms: next,
        observed_ms: 2000,
        ..quota::Report::default()
    };
    quota::Limit::after(Some(before), "p/m", "a2", &report, 100).unwrap()
}

/// Review B3: what is used up is not opened by being told to slow down, with or without a time,
/// nor by the runtime saying when it will try again.
#[test]
fn what_is_used_up_stays_used_up() {
    let untimed = limit("exhausted", "host", "", "a");
    let slowed = after(&untimed, "provider.rate-limit", Some(1), None);
    assert_eq!(
        (slowed.status.as_str(), slowed.retry_at_ms),
        ("exhausted", 0)
    );
    let scheduled = after(&untimed, "provider.quota", None, Some(2500));
    assert_eq!(scheduled.retry_at_ms, 0);
    let timed = quota::Limit {
        retry_at_ms: 90_000_000,
        retry_source: "provider".into(),
        ..untimed
    };
    let slowed = after(&timed, "provider.rate-limit", Some(30_000), None);
    assert_eq!(
        (slowed.status.as_str(), slowed.retry_at_ms),
        ("exhausted", 90_000_000)
    );
}

/// Review M2, N2: what another account ran into with a key or an address of its own is not told;
/// a row from before the keys were kept apart is about the shared login only.
#[test]
fn what_concerns_somebody_else_alone_is_known() {
    let common = |c, e| limit("exhausted", c, e, "a").concerns("b");
    assert!(common("host", "") && common("", "") && common("host", "default"));
    assert!(!common("digest-of-a", ""));
    assert!(!common("", "address-of-a"));
    assert!(!common("host", "address-of-a"));
    assert!(limit("exhausted", "digest-of-a", "", "a").concerns("a"));
    let own = agent_hq_backend::runtime::Source {
        credential: "k".into(),
        endpoint: "default".into(),
        independent: true,
    };
    assert!(!limit("exhausted", "", "", "a").covers(Some(&own)));
    assert!(limit("exhausted", "", "", "a").covers(Some(&Default::default())));
}

/// Review M3: a route taken by one model is taken from the others, and given to none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_route_moves_to_the_model_that_has_it() {
    let lab = quota_lab().await;
    let j = r2a_journal(&lab.h).await;
    let host = agent_hq_backend::runtime::Source::default();
    let answered = |model: &'static str, route: &'static str, at: i64| {
        let (j, host) = (&j, &host);
        async move {
            let event = format!("e-{at}");
            j.limit_succeeded(model, route, host, "owner", &event, &event, at)
                .await
                .unwrap();
        }
    };
    answered("p/beta", "r2", 1000).await;
    answered("p/alpha", "r1", 2000).await;
    let all = j.limits().await.unwrap();
    let routes = |m: &str| all.iter().find(|l| l.model == m).unwrap().routes.clone();
    assert_eq!(
        (routes("p/beta"), routes("p/alpha")),
        (vec!["r2".to_string()], vec!["r1".to_string()])
    );
}

/// Review N3: a folder that names very many providers cannot make the Executor's answer about its
/// instruction too large to be sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_with_very_many_providers_ends_like_any_other() {
    let lab = quota_lab().await;
    let many: Vec<String> = (0..20_000).map(|i| format!(r#""a{i}":{{}}"#)).collect();
    let config = format!(r#"{{"provider":{{{}}}}}"#, many.join(","));
    std::fs::write(lab.h.workspace_root.join("e03-ws/opencode.json"), config).unwrap();
    let sid = lab.create(ONE, "req-n30-0001").await;
    lab.completed(&sid).await;
    let next = lab.create(ONE, "req-n30-0002").await;
    lab.completed(&next).await;
}

/// Review N4: what runs into trouble at an address of its own says nothing of the shared one.
#[test]
fn an_address_of_its_own_keeps_its_trouble() {
    let own = agent_hq_backend::runtime::Source {
        endpoint: "address-of-a".into(),
        ..Default::default()
    };
    let (credential, endpoint) = quota::scope_of("exhausted", &own);
    assert_eq!(
        (credential.as_str(), endpoint.as_str()),
        ("host", "address-of-a")
    );
    let shared = limit("exhausted", "host", "", "a");
    assert!(shared.covers(Some(&own)));
    assert!(!shared.answered_by(&own));
    assert!(shared.answered_by(&Default::default()));
    assert!(!limit("exhausted", "host", "address-of-a", "a").covers(Some(&Default::default())));
}

/// Review B3: the runtime's own schedule does not shorten a time the provider named.
#[test]
fn a_time_of_the_provider_is_not_shortened_by_the_runtime() {
    let timed = quota::Limit {
        retry_at_ms: 90_000_000,
        retry_source: "provider".into(),
        ..limit("exhausted", "host", "", "a")
    };
    let scheduled = after(&timed, "provider.quota", None, Some(4000));
    assert_eq!(scheduled.retry_at_ms, 90_000_000);
}

/// Review B3: a time the runtime chose for itself is not the provider's. Told later that the
/// allowance is used up with no time, the hold has none.
#[test]
fn a_schedule_of_the_runtime_does_not_become_the_providers_time() {
    let scheduled = quota::Limit {
        retry_at_ms: 60_000,
        retry_source: "runtime".into(),
        ..limit("exhausted", "host", "", "a")
    };
    let told = after(&scheduled, "provider.quota", None, None);
    assert_eq!(told.retry_at_ms, 0);
    let slowed = after(&scheduled, "provider.rate-limit", Some(1), None);
    assert_eq!(
        (slowed.status.as_str(), slowed.retry_at_ms),
        ("exhausted", 0)
    );
}

/// E05 Batch 5.1.1, review S3: a workspace taken away must not take the question about the quota
/// with it: what still waits in the other workspace is still asked about and let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_taken_workspace_does_not_hide_the_question_about_the_quota() {
    let lab = quota_lab().await;
    let other = lab.workspace("b-ws").await;
    lab.refused("PFAIL:free-limit", "req-q99-0001").await;
    lab.queued(ONE, "req-q99-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let (s, v) = lab.try_create(&other, ONE, "req-q99-0003").await;
    assert!([201, 202].contains(&s), "{s} {v}");
    let kept = v["id"].as_str().unwrap().to_string();
    lab.waits_for(&kept, &["PROVIDER_QUOTA_EXHAUSTED"]).await;
    r2b_sql(
        &lab.h,
        &format!(
            "UPDATE workspace SET owner_principal='nobody' WHERE meta::id(id)='{}';",
            lab.wid
        ),
    )
    .await;
    let item = until("the question moves to what is left", 30, || async {
        let items = lab.quota_items().await;
        (items.len() == 1).then(|| items[0]["id"].as_str().unwrap().to_string())
    })
    .await;
    let (s, v) = lab
        .h
        .call(&lab.cookie, "GET", &format!("/attention/{item}"), None)
        .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["impact"]["sessions"], 1, "{v}");
    let path = format!("/attention/{item}/respond");
    let act = json!({"action": "retry_now"});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&act)).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&kept).await;
}
