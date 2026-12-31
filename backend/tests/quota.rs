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
    j.limit_succeeded("p/m", "", "a1", "e1", 1000)
        .await
        .unwrap();
    assert_eq!(status().await, "exhausted");
    assert!(j.clear_limit("p/m", "owner", 3000).await.unwrap());
    put("provider.quota", "e1", 1000).await;
    assert_eq!(status().await, "unknown");
    j.limit_succeeded("p/m", "", "a2", "e4", 4000)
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

/// E05 batch 3.3: the hold is on a model, not on an account. What lifting it would reach is told
/// before it is done, and it is not done when that includes the work of another account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_hold_is_not_lifted_by_one_account() {
    let lab = quota_lab().await;
    lab.refused("PFAIL:free-limit", "req-q33-0001").await;
    lab.queued(ONE, "req-q33-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    lab.queued(ONE, "req-q33-0003", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    let items = lab.quota_items().await;
    let one = format!("/attention/{}", items[0]["id"].as_str().unwrap());
    let reply = format!("{one}/respond");

    // Only the caller's work waits: the model and the number of sessions are told.
    let (s, v) = lab.h.call(&lab.cookie, "GET", &one, None).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["impact"]["sessions"], json!(2), "{v}");
    assert_eq!(v["impact"]["shared"], json!(false), "{v}");
    assert!(
        v["impact"]["model"].as_str().is_some_and(|m| !m.is_empty()),
        "{v}"
    );
    // Said about another number than there is now: nothing is done.
    let act = json!({"action": "retry_now", "affected": 1});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &reply, Some(&act)).await;
    assert_eq!((s, code(&v)), (409, "IMPACT_CHANGED"), "{v}");

    // Another account has work waiting for the same model.
    let other = r2c_other_login(&lab.h, "mallory").await;
    let wid = lab.h.register_workspace(&other, "other-ws").await;
    let body = json!({"workspace_id": wid, "prompt": ONE, "client_request_id": "req-q33-0004"});
    let (s, theirs) = lab.h.call(&other, "POST", "/sessions", Some(&body)).await;
    assert!([200, 201, 202].contains(&s), "{s} {theirs}");
    let theirs = format!("/sessions/{}", theirs["id"].as_str().unwrap());

    let (_, v) = lab.h.call(&lab.cookie, "GET", &one, None).await;
    assert_eq!(v["impact"]["shared"], json!(true), "{v}");
    assert_eq!(
        v["impact"]["sessions"],
        json!(2),
        "their work is not counted out: {v}"
    );
    let act = json!({"action": "retry_now", "affected": 2});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &reply, Some(&act)).await;
    assert_eq!((s, code(&v)), (409, "SHARED_QUOTA_HOLD"), "{v}");
    // Nor without saying a number.
    let act = json!({"action": "retry_now"});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &reply, Some(&act)).await;
    assert_eq!((s, code(&v)), (409, "SHARED_QUOTA_HOLD"), "{v}");
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    let (_, v) = lab.h.call(&other, "GET", &theirs, None).await;
    assert_eq!(v["status"], "queued", "{v}");
    assert_eq!(lab.h.spawn_count(), 1);
}

/// E05 batch 3.3: the queued work of a revoked account never runs, so it does not keep the hold
/// for everybody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_of_a_revoked_account_does_not_keep_the_hold() {
    let lab = quota_lab().await;
    lab.refused("PFAIL:free-limit", "req-q34-0001").await;
    lab.queued(ONE, "req-q34-0002", "PROVIDER_QUOTA_EXHAUSTED")
        .await;
    let other = r2c_other_login(&lab.h, "mallory").await;
    let wid = lab.h.register_workspace(&other, "other-ws").await;
    let body = json!({"workspace_id": wid, "prompt": ONE, "client_request_id": "req-q34-0003"});
    let (s, theirs) = lab.h.call(&other, "POST", "/sessions", Some(&body)).await;
    assert!([200, 201, 202].contains(&s), "{s} {theirs}");
    tokio::time::sleep(Duration::from_millis(BACKOFF)).await;
    let items = lab.quota_items().await;
    let one = format!("/attention/{}", items[0]["id"].as_str().unwrap());
    let (_, v) = lab.h.call(&lab.cookie, "GET", &one, None).await;
    assert_eq!(v["impact"]["shared"], json!(true), "{v}");

    let gone = json!({"principal": "mallory"});
    let (s, v) = lab
        .h
        .call(&other, "POST", "/admin/revoke", Some(&gone))
        .await;
    assert_eq!(s, 200, "{v}");
    let (_, v) = lab.h.call(&lab.cookie, "GET", &one, None).await;
    assert_eq!(v["impact"]["shared"], json!(false), "{v}");
    let act = json!({"action": "retry_now", "affected": 1});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", &format!("{one}/respond"), Some(&act))
        .await;
    assert_eq!(s, 200, "{v}");
}
