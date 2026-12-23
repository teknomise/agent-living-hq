// Append to a copy of backend/tests/sessions.rs: uses its harness.
/// R-REQ — same client_request_id + same prompt but ANOTHER workspace.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_http_same_request_id_other_workspace() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wa = h.register_workspace(&cookie, "e03-ws").await;
    let wb = h.register_workspace(&cookie, "other-ws").await;
    let body = |w: &str| json!({"workspace_id": w, "prompt": "Create SAME.txt containing exactly SAME_OK.", "client_request_id": "req-r1-same-01"});
    let (s1, v1) = h.call(&cookie, "POST", "/sessions", Some(&body(&wa))).await;
    assert_eq!(s1, 201, "{v1}");
    let (s2, v2) = h.call(&cookie, "POST", "/sessions", Some(&body(&wb))).await;
    println!("R-REQ second request (workspace B) -> {s2} id_same={} requested_ws={wb} returned_ws={}", v2["id"] == v1["id"], v2["workspace_id"]);
    assert_eq!(s2, 409, "request id reused for another workspace was silently mapped to the first session: {v2}");
}

