//! AHQ-E04.07: the Attention Manager, with real processes (SurrealDB, Executor, Control Plane) and a
//! fake runtime. T-numbers are those of the work order. T17/T20 also live in the older suites.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

/// Asks for permission, then writes `ASKED.txt`.
const ASK2: &str = "ASK Create SECOND.txt containing exactly SECOND_OK.";

impl Lab {
    async fn attention(&self) -> Value {
        let (s, v) = self.h.call(&self.cookie, "GET", "/attention", None).await;
        assert_eq!(s, 200, "{v}");
        v
    }

    /// The open items of one kind.
    async fn active(&self, kind: &str) -> Vec<Value> {
        let all = self.attention().await;
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["active"] == true && i["kind"] == kind)
            .cloned()
            .collect()
    }

    async fn item(&self, id: &str) -> Value {
        let path = format!("/attention/{id}");
        let (s, v) = self.h.call(&self.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{v}");
        v
    }

    async fn item_is(&self, id: &str, state: &str) -> Value {
        until(state, 30, || async {
            let v = self.item(id).await;
            (v["state"] == state).then_some(v)
        })
        .await
    }

    /// A session whose runtime now waits for a decision, and the one item that stands for it.
    async fn asked(&self, wid: &str, prompt: &str, crid: &str) -> (String, Value) {
        let (s, v) = self.try_create(wid, prompt, crid).await;
        assert_eq!(s, 201, "{v}");
        let sid = v["id"].as_str().unwrap().to_string();
        (sid.clone(), self.open_permission(&sid).await)
    }

    async fn open_permission(&self, sid: &str) -> Value {
        until("a permission item", 30, || async {
            let all = self.active("permission").await;
            all.into_iter()
                .find(|i| i["session_id"] == sid && i["state"] == "OPEN")
        })
        .await
    }

    async fn respond(&self, id: &str, action: &str) -> (u16, Value) {
        let path = format!("/attention/{id}/respond");
        let body = json!({"action": action});
        self.h.call(&self.cookie, "POST", &path, Some(&body)).await
    }

    /// The decisions the runtime itself received.
    fn replies(&self) -> Vec<String> {
        let log = oc_log_of(&self.h, "e03-ws");
        log.lines()
            .filter(|l| l.starts_with("reply "))
            .map(String::from)
            .collect()
    }
}

fn id(i: &Value) -> String {
    i["id"].as_str().unwrap().to_string()
}

/// T01, T02, T04, T06, T11, T18: one real request, one item however often it is seen; approving it
/// reaches the runtime once, also when pressed twice, and closes it with the proof.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_t02_t04_t06_t18_one_request_one_item_one_effect() {
    let lab = lab().await;
    let (sid, item) = lab.asked(&lab.wid, ASK, "req-a01-0001").await;
    assert_eq!(item["reason"], "Runtime meminta izin: edit");
    assert_eq!(item["actions"], json!(["approve_once", "reject"]));
    assert_eq!(item["owner"], "owner");
    assert_eq!(item["agent_profile"]["principal"], "owner");
    assert_eq!(item["attempt_id"], format!("{sid}-a1").as_str());
    for key in [
        "native_session_id",
        "native_request_id",
        "executor_instance_id",
    ] {
        assert!(item[key].is_string(), "{key}: {item}");
    }
    // The watcher sees the same request again every 400 ms.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let v = lab.attention().await;
    assert_eq!(
        v["counts"],
        json!({"active": 1, "open": 1, "acknowledged": 0, "unverified": 0})
    );
    assert_eq!(count_rows(&lab.h, "attention_item").await, 1);

    // Seen is not answered.
    let ack = format!("/attention/{}/acknowledge", id(&item));
    let (s, seen) = lab
        .h
        .call(&lab.cookie, "POST", &ack, Some(&json!({})))
        .await;
    assert_eq!((s, &seen["state"]), (200, &json!("ACKNOWLEDGED")), "{seen}");
    assert!(seen["resolved_ms"].is_null());
    assert_eq!(lab.replies().len(), 0);

    let first = id(&item);
    let (a, b) = tokio::join!(
        lab.respond(&first, "approve_once"),
        lab.respond(&first, "approve_once")
    );
    assert_eq!((a.0, b.0), (200, 200), "{a:?} {b:?}");
    let done = lab.item_is(&first, "RESOLVED").await;
    assert_eq!(done["decision"], "once");
    assert_eq!(done["resolved_by"], "owner");
    assert_eq!(done["evidence"]["source"], "command_ledger", "{done}");
    assert_eq!(done["actions"], json!([]));
    lab.completed(&sid).await;
    assert_eq!(lab.replies().len(), 1);
    assert!(lab.replies()[0].ends_with(" once"));
    assert_eq!(lab.respond(&first, "approve_once").await.0, 200);
    let (s, v) = lab.respond(&first, "reject").await;
    assert_eq!((s, code(&v)), (409, "ATTENTION_CLOSED"), "{v}");
    assert_eq!(lab.replies().len(), 1);
    assert_eq!(lab.attention().await["counts"]["active"], 0);
}

/// T05, and no surprise item for what a human turned down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_reject_closes_that_request() {
    let lab = lab().await;
    let (sid, item) = lab.asked(&lab.wid, ASK, "req-a05-0001").await;
    let (s, v) = lab.respond(&id(&item), "reject").await;
    assert_eq!(s, 200, "{v}");
    let done = lab.item_is(&id(&item), "REJECTED").await;
    assert_eq!(done["decision"], "reject");
    lab.h.wait_session(&lab.cookie, &sid, "failed", 40).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(lab.active("failure").await.is_empty());
    assert!(lab.replies()[0].ends_with(" reject"));
}

/// T07: approve and reject at the same moment are one decision.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_approve_and_reject_together_are_one_decision() {
    let lab = lab().await;
    let (_, item) = lab.asked(&lab.wid, ASK, "req-a07-0001").await;
    let target = id(&item);
    let (a, b) = tokio::join!(
        lab.respond(&target, "approve_once"),
        lab.respond(&target, "reject")
    );
    let mut codes = [a.0, b.0];
    codes.sort_unstable();
    assert_eq!(codes, [200, 409], "{a:?} {b:?}");
    let done = until("closed", 30, || async {
        let v = lab.item(&target).await;
        (v["active"] == false).then_some(v)
    })
    .await;
    assert_eq!(lab.replies().len(), 1);
    let said = if done["decision"] == "once" {
        " once"
    } else {
        " reject"
    };
    assert!(
        lab.replies()[0].ends_with(said),
        "{done} {:?}",
        lab.replies()
    );
}

/// T03: two requests of one session keep their own identity; answering one leaves the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_two_requests_stay_apart() {
    let lab = lab().await;
    let (sid, one) = lab.asked(&lab.wid, ASK, "req-a03-0001").await;
    assert_eq!(lab.respond(&id(&one), "approve_once").await.0, 200);
    lab.completed(&sid).await;
    let (s, v) = lab.say(&sid, ASK2, "req-a03-0002").await;
    assert_eq!(s, 201, "{v}");
    let two = lab.open_permission(&sid).await;
    assert_ne!(id(&one), id(&two));
    assert_ne!(one["native_request_id"], two["native_request_id"]);
    assert_eq!(two["attempt_id"], format!("{sid}-a2").as_str());
    // T12: the answer to the first attempt's request does nothing to the second.
    let (s, v) = lab.respond(&id(&one), "reject").await;
    assert_eq!((s, code(&v)), (409, "ATTENTION_CLOSED"), "{v}");
    let old = one["native_request_id"].as_str().unwrap();
    let path = format!("permissions/{old}/reply");
    let attempt = format!("{sid}-a1");
    let stale = json!({"decision": "once", "attempt_id": attempt});
    let (s, v) = lab.post(&sid, &path, stale).await;
    assert_eq!((s, code(&v)), (409, "STALE_COMMAND"), "{v}");
    assert_eq!(lab.item(&id(&two)).await["state"], "OPEN");
    assert_eq!(lab.replies().len(), 1);
}

/// T03: two requests open at the same time are two items; answering one leaves the other open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_two_open_requests_are_two_items() {
    let lab = lab().await;
    let prompt = "ASK PAIR Create FIRST.txt containing exactly FIRST_OK.";
    let (s, v) = lab.try_create(&lab.wid, prompt, "req-a33-0001").await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let both = until("two items", 30, || async {
        let all = lab.active("permission").await;
        (all.len() == 2).then_some(all)
    })
    .await;
    assert_ne!(id(&both[0]), id(&both[1]));
    assert_ne!(both[0]["native_request_id"], both[1]["native_request_id"]);
    assert_eq!(both[0]["attempt_id"], both[1]["attempt_id"]);
    assert_eq!(lab.respond(&id(&both[0]), "approve_once").await.0, 200);
    lab.item_is(&id(&both[0]), "RESOLVED").await;
    assert_eq!(lab.item(&id(&both[1])).await["state"], "OPEN");
    assert_eq!(lab.attention().await["counts"]["active"], 1);
    assert_eq!(lab.replies().len(), 1);
    assert_eq!(lab.respond(&id(&both[1]), "approve_once").await.0, 200);
    lab.completed(&sid).await;
    lab.item_is(&id(&both[1]), "RESOLVED").await;
    assert_eq!(lab.replies().len(), 2);
}

/// T08, T19: somebody else sees nothing of it and can do nothing with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_t19_only_the_owner_sees_and_answers() {
    let lab = lab().await;
    let (_, item) = lab.asked(&lab.wid, ASK, "req-a08-0001").await;
    let other = r2c_other_login(&lab.h, "mallory").await;
    let (s, v) = lab.h.call(&other, "GET", "/attention", None).await;
    assert_eq!((s, &v["counts"]["active"]), (200, &json!(0)), "{v}");
    assert_eq!(v["items"], json!([]));
    let base = format!("/attention/{}", id(&item));
    for (method, path, body) in [
        ("GET", base.clone(), None),
        ("POST", format!("{base}/acknowledge"), Some(json!({}))),
        (
            "POST",
            format!("{base}/respond"),
            Some(json!({"action": "approve_once"})),
        ),
    ] {
        let (s, v) = lab.h.call(&other, method, &path, body.as_ref()).await;
        assert_eq!(s, 403, "{method} {path}: {v}");
    }
    let (s, _) = lab.h.call("", "GET", "/attention", None).await;
    assert_eq!(s, 401);
    assert_eq!(lab.item(&id(&item)).await["state"], "OPEN");
    assert_eq!(lab.replies().len(), 0);
}

/// T08: a cookie alone decides nothing, and neither does an account that was revoked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_no_csrf_and_revoked_decide_nothing() {
    // The last owner cannot be revoked (E05): another one remains.
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_TOKENS", "mallory:static-token-of-mallory".into()));
    lab.h
        .server_env
        .push(("AHQ_OWNER_PRINCIPALS", "mallory".into()));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let (_, item) = lab.asked(&lab.wid, ASK, "req-a88-0001").await;
    let base = format!("/attention/{}", id(&item));
    let cookie = [("cookie".to_string(), format!("ahq_session={}", lab.cookie))];
    for (path, body) in [
        (format!("{base}/respond"), json!({"action": "approve_once"})),
        (format!("{base}/acknowledge"), json!({})),
    ] {
        let (s, _, text) = raw(lab.h.port, "POST", &path, Some(&body), &cookie)
            .await
            .unwrap();
        assert_eq!(s, 403, "{path}: {text}");
    }
    assert_eq!(lab.item(&id(&item)).await["state"], "OPEN");

    let revoke = json!({"principal": "owner"});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/admin/revoke", Some(&revoke))
        .await;
    assert_eq!(s, 200, "{v}");
    let approve = json!({"action": "approve_once"});
    for (method, path, body) in [
        ("GET", "/attention".to_string(), None),
        ("GET", base.clone(), None),
        ("POST", format!("{base}/respond"), Some(&approve)),
    ] {
        let (s, v) = lab.h.call(&lab.cookie, method, &path, body).await;
        assert_eq!((s, code(&v)), (403, "REVOKED"), "{method} {path}: {v}");
    }
    assert_eq!(lab.replies().len(), 0);
}

/// T09, T10: the item is in the database. A new Control Plane does not offer it until the runtime
/// has confirmed it, and then it is the same item.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t09_t10_it_survives_the_control_plane() {
    let mut lab = lab().await;
    let (sid, item) = lab.asked(&lab.wid, ASK, "req-a09-0001").await;
    lab.h.restart_server_sigkill().await;
    let cookie = lab.h.login().await;
    lab.cookie = cookie;
    let again = lab.open_permission(&sid).await;
    assert_eq!(id(&again), id(&item));
    assert_eq!(again["created_ms"], item["created_ms"]);
    assert_eq!(count_rows(&lab.h, "attention_item").await, 1);
    assert_eq!(lab.respond(&id(&item), "approve_once").await.0, 200);
    lab.completed(&sid).await;
    lab.item_is(&id(&item), "RESOLVED").await;
}

/// T13, T14, T15: with the Executor gone nothing is known: the item stays, says so, offers nothing
/// and takes no answer. When the execution turns out to be over, it expires with that as the reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t13_t14_t15_an_executor_gone_is_told_as_it_is() {
    let mut lab = lab().await;
    let (_, item) = lab.asked(&lab.wid, ASK, "req-a14-0001").await;
    lab.kill_executor().await;
    let v = lab.item_is(&id(&item), "UNVERIFIED").await;
    assert_eq!((&v["active"], &v["actions"]), (&json!(true), &json!([])));
    assert_eq!(lab.attention().await["counts"]["unverified"], 1);
    let (s, a) = lab.respond(&id(&item), "approve_once").await;
    assert_eq!((s, code(&a)), (409, "ATTENTION_UNVERIFIED"), "{a}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(lab.item(&id(&item)).await["state"], "UNVERIFIED");
    // A new Executor does not have the request. Nobody can say it was answered.
    lab.h.spawn_executor().await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let v = lab.item(&id(&item)).await;
    assert!(
        ["UNVERIFIED", "EXPIRED"].contains(&v["state"].as_str().unwrap()),
        "{v}"
    );
    assert!(v["decision"].is_null());
    let (s, a) = lab.respond(&id(&item), "approve_once").await;
    assert_eq!(s, 409, "{a}");
    assert_eq!(lab.replies().len(), 0);
}

/// T16: stopping the execution takes its request with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t16_a_stop_cancels_what_was_asked() {
    let lab = lab().await;
    let (sid, item) = lab.asked(&lab.wid, ASK, "req-a16-0001").await;
    let (s, v) = lab.post(&sid, "cancel", json!({})).await;
    assert_eq!(s, 200, "{v}");
    let done = lab.item_is(&id(&item), "CANCELLED").await;
    assert_eq!(done["evidence"]["attempt_phase"], "CANCELLED", "{done}");
    let (s, v) = lab.respond(&id(&item), "approve_once").await;
    assert_eq!((s, code(&v)), (409, "ATTENTION_CLOSED"), "{v}");
    let rid = item["native_request_id"].as_str().unwrap();
    let path = format!("permissions/{rid}/reply");
    let (s, v) = lab.post(&sid, &path, json!({"decision": "once"})).await;
    assert_eq!(s, 409, "{v}");
    assert_eq!(lab.replies().len(), 0);
}

/// T17: waiting for a slot or a workspace asks for nobody. A workspace that is gone does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t17_an_ordinary_queue_is_no_attention() {
    let lab = lab().await;
    let (wb, wc) = (lab.workspace("ws-b").await, lab.workspace("ws-c").await);
    let a = lab.create(HOLD, "req-a17-0001").await;
    lab.running(&a).await;
    waits(
        &lab.try_create(&wb, ONE, "req-a17-0002").await,
        &["EXECUTION_SLOT_EXHAUSTED"],
    );
    let c = lab.try_create(&wc, ONE, "req-a17-0003").await.1["id"].clone();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(lab.attention().await["counts"]["active"], 0);

    std::fs::remove_dir_all(lab.h.workspace_root.join("ws-c")).unwrap();
    let item = until("a blocked item", 30, || async {
        lab.active("blocked").await.pop()
    })
    .await;
    assert_eq!(item["session_id"], c);
    assert_eq!(item["detail"]["code"], "WORKSPACE_UNAVAILABLE");
    assert_eq!(lab.active("blocked").await.len(), 1);
    let c = c.as_str().unwrap();
    assert_eq!(lab.post(c, "cancel", json!({})).await.0, 200);
    lab.item_is(&id(&item), "CANCELLED").await;
}

/// A failure nobody asked for is shown until somebody says they have dealt with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_waits_for_somebody() {
    let file = std::env::temp_dir().join(format!("ahq-att-refuse-{}", std::process::id()));
    std::fs::write(&file, "INVALID_REQUEST").unwrap();
    let lab = lab_with(&[("AHQ_TEST_REFUSE_FILE", file.to_str().unwrap())]).await;
    let (s, _) = lab.try_create(&lab.wid, ONE, "req-aff-0001").await;
    assert!(s >= 400);
    let item = until("a failure item", 30, || async {
        lab.active("failure").await.pop()
    })
    .await;
    assert_eq!(item["actions"], json!(["dismiss"]));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(lab.active("failure").await.len(), 1);
    let (s, v) = lab.respond(&id(&item), "dismiss").await;
    assert_eq!((s, &v["state"]), (200, &json!("RESOLVED")), "{v}");
    assert_eq!(v["resolved_by"], "owner");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(lab.active("failure").await.is_empty());
    let _ = std::fs::remove_file(file);
}

/// An execution whose end cannot be proven asks for a human, once it has stayed that way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unproven_execution_asks_for_somebody() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-aun-0001").await;
    lab.running(&sid).await;
    lab.kill_executor().await;
    lab.h.spawn_executor().await;
    let item = until("a recovery item", 60, || async {
        lab.active("recovery").await.pop()
    })
    .await;
    assert_eq!(item["session_id"], sid.as_str());
    assert_eq!(item["actions"], json!([]));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(lab.active("recovery").await.len(), 1);
}

/// What is opened again has not been seen yet, so it can be acknowledged again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reopened_item_is_not_already_acknowledged() {
    let lab = lab().await;
    let (_, item) = lab.asked(&lab.wid, ASK, "req-reopen-0001").await;
    let ack = format!("/attention/{}/acknowledge", id(&item));
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", &ack, Some(&json!({})))
        .await;
    assert_eq!((s, &v["state"]), (200, &json!("ACKNOWLEDGED")), "{v}");
    // It was thought gone while the runtime still asks.
    r2b_sql(
        &lab.h,
        &format!(
            "UPDATE attention_item SET state='EXPIRED' WHERE attention_id='{}';",
            id(&item)
        ),
    )
    .await;
    let again = lab.item_is(&id(&item), "OPEN").await;
    assert!(again["acknowledged_ms"].is_null(), "{again}");
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", &ack, Some(&json!({})))
        .await;
    assert_eq!((s, &v["state"]), (200, &json!("ACKNOWLEDGED")), "{v}");
}
