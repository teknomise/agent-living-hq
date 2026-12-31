//! E05.03: what the agent is doing is told only from the events of its runtime, as a kind of work
//! and never as the command or the file.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

async fn active(lab: &Lab, sid: &str, kind: &str) -> Value {
    until(kind, 20, || async {
        let v = lab.get(sid).await;
        (v["activity"]["kind"] == kind).then_some(v)
    })
    .await
}

async fn stop(lab: &Lab, sid: &str) {
    lab.post(sid, "cancel", json!({})).await;
    lab.h.wait_session(&lab.cookie, sid, "cancelled", 30).await;
}

/// The words of the list and of one session are the same, and hold nothing of the call itself.
#[tokio::test]
async fn a_tool_of_the_runtime_is_told_as_a_kind_of_work() {
    let lab = lab().await;
    for (n, (prompt, kind)) in [
        ("USE:read HOLD", "reading"),
        ("USE:edit HOLD", "writing"),
        ("USE:shell:ls -la HOLD", "command"),
        ("USE:shell:npm test HOLD", "test"),
        ("USE:todowrite HOLD", "working"),
    ]
    .into_iter()
    .enumerate()
    {
        let sid = lab.create(prompt, &format!("activity-{n}")).await;
        let one = active(&lab, &sid, kind).await;
        let keys: Vec<&String> = one["activity"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["ended_ms", "kind", "since_ms"], "{one}");
        assert!(one["activity"]["ended_ms"].is_null(), "{one}");
        assert!(one["activity"]["since_ms"].as_i64().unwrap() > 0, "{one}");
        let (s, list) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
        assert_eq!(s, 200, "{list}");
        let row = list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == sid.as_str())
            .unwrap();
        assert_eq!(row["activity"], one["activity"], "{row}");
        stop(&lab, &sid).await;
        assert!(lab.get(&sid).await["activity"].is_null(), "after the end");
    }
}

/// A call that ended is said to have ended; without any call nothing is claimed.
#[tokio::test]
async fn an_ended_call_has_an_end_and_no_call_claims_nothing() {
    let lab = lab().await;
    let sid = lab.create("HOLD", "act-none").await;
    lab.see(&sid, "running", |l| l["runtime_state"] == "running")
        .await;
    assert!(lab.get(&sid).await["activity"].is_null());
    stop(&lab, &sid).await;
    let sid = lab.create("USE:read DONE HOLD", "act-done").await;
    let v = until("the end of the call", 20, || async {
        let v = lab.get(&sid).await;
        v["activity"]["ended_ms"].is_number().then_some(v)
    })
    .await;
    assert_eq!(v["activity"]["kind"], "reading", "{v}");
    stop(&lab, &sid).await;
}
