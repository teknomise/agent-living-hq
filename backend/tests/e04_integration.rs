//! AHQ-E04.11: the parts of E04 working together, with real processes (SurrealDB, Executor, Control
//! Plane) and a fake runtime. S-numbers are the scenarios of the work order. Scenarios with their
//! own suite elsewhere are listed in docs/verification/e04-11/README.md.
//!
//! Executions side by side exist here only because the runtimes are fake and the build is a test
//! build (`AHQ_UNSAFE_CONCURRENT_NATIVE`). It says nothing about native runtimes side by side.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

impl Lab {
    async fn attention(&self) -> Vec<Value> {
        let (s, v) = self.h.call(&self.cookie, "GET", "/attention", None).await;
        assert_eq!(s, 200, "{v}");
        let all = v["items"].as_array().unwrap().clone();
        all.into_iter().filter(|i| i["active"] == true).collect()
    }

    async fn asking(&self, sid: &str) -> Value {
        until("a permission request", 40, || async {
            let v = self.get(sid).await;
            v["pending_permissions"][0].is_object().then_some(v)
        })
        .await
    }

    async fn approve(&self, sid: &str) {
        let v = self.asking(sid).await;
        let rid = v["pending_permissions"][0]["id"].as_str().unwrap();
        let path = format!("permissions/{rid}/reply");
        let (s, a) = self.post(sid, &path, json!({"decision": "once"})).await;
        assert_eq!(s, 200, "{a}");
    }

    /// S23, S24: when every end is proven, nothing is reserved, claimed, waiting or asked, and
    /// registry, command ledger and checkpoints tell the same story.
    async fn all_settled(&self, sessions: &[String]) {
        let j = r2a_journal(&self.h).await;
        until("nothing reserved or waiting", 30, || async {
            let held = j.held_writers().await.unwrap();
            let waiting = j.waiting().await.unwrap();
            let open = j.list_open_attempts().await.unwrap();
            (held.is_empty() && waiting.is_empty() && open.is_empty()).then_some(())
        })
        .await;
        for sid in sessions {
            let v = self.get(sid).await;
            let status = v["status"].as_str().unwrap();
            assert!(
                ["completed", "failed", "cancelled"].contains(&status),
                "{v}"
            );
            assert!(!self.claimed(sid).await, "claim kept: {v}");
            assert_eq!(v["lifecycle"]["runtime_state"], "ended", "{v}");
            let path = format!("/sessions/{sid}/continuity");
            let (s, c) = self.h.call(&self.cookie, "GET", &path, None).await;
            assert_eq!(s, 200, "{c}");
            let last = v["attempts"].as_array().unwrap().last().unwrap().clone();
            assert_eq!(c["phase"], last["phase"], "{c} {v}");
            assert_eq!(c["checkpoint"]["attempt_id"], last["attempt_id"], "{c} {v}");
            assert_eq!(c["checkpoint"]["phase"], last["phase"], "{c}");
            assert!(
                c["conditions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|k| k["code"] == "WORKSPACE_CHANGED_OUTSIDE"),
                "{c}"
            );
        }
        let asked: Vec<Value> = self
            .attention()
            .await
            .into_iter()
            .filter(|i| i["kind"] != "failure")
            .collect();
        assert!(asked.is_empty(), "{asked:?}");
    }
}

/// S01, S02: several sessions asked for at the same moment each run once, one after another.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn s01_s02_sessions_created_together_take_turns() {
    let lab = lab().await;
    let other = lab.workspace("e03-b").await;
    let third = lab.workspace("e03-c").await;
    let (a, b, c) = tokio::join!(
        lab.try_create(&lab.wid, ASK, "req-s01-0001"),
        lab.try_create(&other, ASK, "req-s01-0002"),
        lab.try_create(&third, ASK, "req-s01-0003"),
    );
    let mut ids = Vec::new();
    let mut waiting = 0;
    for (s, v) in [a, b, c] {
        assert!([200, 201, 202].contains(&s), "{s} {v}");
        waiting += usize::from(v["status"] == "queued");
        ids.push(v["id"].as_str().unwrap().to_string());
    }
    assert_eq!(waiting, 2, "one native execution at a time");
    for _ in 0..3 {
        let now = until("the one whose turn it is", 40, || async {
            for sid in &ids {
                if lab.get(sid).await["pending_permissions"][0].is_object() {
                    return Some(sid.clone());
                }
            }
            None
        })
        .await;
        let mut running = 0;
        for sid in &ids {
            running += usize::from(lab.get(sid).await["status"] == "running");
        }
        assert!(running <= 1, "two at once");
        lab.approve(&now).await;
        lab.completed(&now).await;
    }
    assert_eq!((lab.h.spawn_count(), prompts(&lab.h)), (3, 1));
    lab.all_settled(&ids).await;
}

/// S03, S04, S05 (fake runtimes only): two workspaces at once, a second writer waits, stopping one
/// leaves the other alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn s03_s04_s05_side_by_side_with_fake_runtimes() {
    let lab = lab_with(&[("AHQ_UNSAFE_CONCURRENT_NATIVE", "1")]).await;
    let other = lab.workspace("e03-b").await;
    let one = lab.create(HOLD, "req-s04-0001").await;
    let (s, v) = lab.try_create(&other, HOLD, "req-s04-0002").await;
    assert_eq!(s, 201, "{v}");
    let two = v["id"].as_str().unwrap().to_string();
    lab.running(&one).await;
    lab.running(&two).await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-s04-0003").await;
    assert_eq!(v["status"], "queued", "{v}");
    assert!(why(&v).contains(&"WORKSPACE_BUSY"), "{v}");
    assert!([200, 201, 202].contains(&s), "{s}");
    let third = v["id"].as_str().unwrap().to_string();
    let (s, v) = lab.post(&one, "cancel", json!({})).await;
    assert!([200, 202].contains(&s), "{s} {v}");
    lab.h.wait_session(&lab.cookie, &one, "cancelled", 40).await;
    assert_eq!(lab.get(&two).await["status"], "running");
    lab.completed(&third).await;
    assert_eq!(lab.get(&two).await["status"], "running");
    lab.post(&two, "cancel", json!({})).await;
    lab.h.wait_session(&lab.cookie, &two, "cancelled", 40).await;
    lab.all_settled(&[one, two, third]).await;
}

async fn stream(lab: &Lab, execution: &str, after: u64) -> Value {
    let url = format!(
        "ws://127.0.0.1:{}/ws?session_id={execution}&after_seq={after}&generation=1",
        lab.h.port
    );
    let mut req = url.into_client_request().unwrap();
    let cookie = format!("ahq_session={}", lab.cookie);
    req.headers_mut().insert("cookie", cookie.parse().unwrap());
    let origin = format!("http://127.0.0.1:{}", lab.h.port);
    req.headers_mut().insert("origin", origin.parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.expect("stream");
    let first = tokio::time::timeout(Duration::from_secs(15), ws.next())
        .await
        .expect("a frame")
        .expect("open")
        .expect("read");
    serde_json::from_str(first.to_text().unwrap()).unwrap()
    // Dropping `ws` here is the disconnect.
}

/// S08 (E0407-R2): the stream is lost and opened again while a request is pending: the same one
/// request, answerable once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn s08_the_stream_comes_back_while_a_request_waits() {
    let lab = lab().await;
    let sid = lab.create(ASK, "req-s08-0001").await;
    let v = lab.asking(&sid).await;
    let execution = v["attempts"][0]["executor_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let before = lab.attention().await;
    assert_eq!(before.len(), 1, "{before:?}");
    let mut head = 0;
    for _ in 0..3 {
        let frame = stream(&lab, &execution, head).await;
        head = frame["head_seq"].as_u64().unwrap_or(head);
        let now = lab.attention().await;
        assert_eq!(now.len(), 1, "{now:?}");
        assert_eq!(now[0]["id"], before[0]["id"]);
    }
    lab.approve(&sid).await;
    lab.completed(&sid).await;
    assert_eq!(lab.h.spawn_count(), 1);
    lab.all_settled(&[sid]).await;
}

/// S10: a restart with something running and asking, and something waiting behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn s10_a_restart_with_work_attention_and_a_queue() {
    let mut lab = lab().await;
    let one = lab.create(ASK, "req-s10-0001").await;
    lab.asking(&one).await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-s10-0002").await;
    assert!([200, 202].contains(&s), "{s} {v}");
    let two = v["id"].as_str().unwrap().to_string();
    let before = lab.attention().await;
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    until("the request again", 40, || async {
        let now = lab.attention().await;
        (now.len() == 1 && now[0]["id"] == before[0]["id"] && now[0]["state"] == "OPEN")
            .then_some(())
    })
    .await;
    assert_eq!(lab.get(&two).await["status"], "queued");
    lab.approve(&one).await;
    lab.completed(&one).await;
    lab.completed(&two).await;
    assert_eq!(lab.h.spawn_count(), 2);
    lab.all_settled(&[one, two]).await;
}

/// E0407-R3: the runtime gives up on its own request. It is no longer offered, and a late answer is
/// refused without reaching the runtime.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e0407_r3_a_request_the_runtime_gave_up() {
    let lab = lab().await;
    let prompt = "DROPASK ASK Create ASKED.txt containing exactly ASKED_OK.";
    let sid = lab.create(prompt, "req-r3-00001").await;
    let v = lab.asking(&sid).await;
    let rid = v["pending_permissions"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = lab.attention().await[0].clone();
    until("the request is gone", 40, || async {
        lab.attention().await.is_empty().then_some(())
    })
    .await;
    let path = format!("/attention/{}/respond", item["id"].as_str().unwrap());
    let act = json!({"action": "approve_once"});
    let (s, a) = lab.h.call(&lab.cookie, "POST", &path, Some(&act)).await;
    assert_eq!((s, code(&a)), (409, "ATTENTION_CLOSED"), "{a}");
    let path = format!("permissions/{rid}/reply");
    let (s, a) = lab.post(&sid, &path, json!({"decision": "once"})).await;
    assert!(s >= 400, "{s} {a}");
    assert!(!oc_log(&lab.h).contains("reply "), "{}", oc_log(&lab.h));
    assert_eq!(lab.get(&sid).await["status"], "running");
    lab.post(&sid, "cancel", json!({})).await;
    lab.h.wait_session(&lab.cookie, &sid, "cancelled", 40).await;
    lab.all_settled(&[sid]).await;
}
