//! E0406-R2: an account that was revoked stays revoked, whatever is restarted.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

async fn get(h: &Harness, cookie: &str, path: &str) -> (u16, Value) {
    h.call(cookie, "GET", path, None).await
}

async fn revoke(h: &Harness, cookie: &str, principal: &str) -> (u16, Value) {
    let body = json!({"principal": principal});
    h.call(cookie, "POST", "/admin/revoke", Some(&body)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_account_stays_revoked_after_a_restart() {
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_TOKENS", "mallory:static-token-of-mallory".into()));
    lab.h.restart_server_sigkill().await;
    let owner = lab.h.login().await;
    let mallory = r2c_other_login(&lab.h, "mallory").await;
    assert_eq!(get(&lab.h, &mallory, "/sessions").await.0, 200);
    let (s, v) = revoke(&lab.h, &owner, "mallory").await;
    assert_eq!(s, 200, "{v}");
    lab.h.restart_server_sigkill().await;

    let (s, v) = get(&lab.h, &mallory, "/sessions").await;
    assert_eq!((s, code(&v)), (403, "REVOKED"), "{v}");
    let bearer = [(
        "authorization".to_string(),
        "Bearer static-token-of-mallory".to_string(),
    )];
    for path in [
        "/sessions",
        "/me",
        "/workspaces",
        "/resources",
        "/executor/status",
    ] {
        let (s, v, _) = raw(lab.h.port, "GET", path, None, &bearer).await.unwrap();
        assert_eq!(s, 403, "{path}: {v}");
    }

    // Who decided it, and when, can be read by the operator only.
    let (s, v) = get(&lab.h, &owner, "/admin/revocations").await;
    assert_eq!(s, 200, "{v}");
    let row = &v["revocations"][0];
    assert_eq!(row["principal"], "mallory", "{v}");
    assert_eq!(row["revoked_by"], "owner", "{v}");
    assert!(row["revoked_ms"].as_i64().unwrap() > 0, "{v}");
    let other = r2c_other_login(&lab.h, "eve").await;
    assert_eq!(get(&lab.h, &other, "/admin/revocations").await.0, 403);
}

/// The password of a revoked account opens nothing, and what it had queued is not sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_login_and_queued_work_do_not_bring_the_right_back() {
    let mut lab = lab().await;
    lab.create(HOLD, "req-rev-0001").await;
    lab.try_create(&lab.wid, ONE, "req-rev-0002").await;
    let (s, v) = revoke(&lab.h, &lab.cookie, "owner").await;
    assert_eq!(s, 200, "{v}");
    lab.h.restart_server_sigkill().await;
    let body = json!({"principal": "owner", "password": OWNER_PASSWORD});
    let (s, v, _) = raw(lab.h.port, "POST", "/auth/login", Some(&body), &[])
        .await
        .unwrap();
    assert_eq!(s, 403, "{v}");
    assert_eq!(get(&lab.h, &lab.cookie, "/sessions").await.0, 403);
    let spawns = lab.h.spawn_count();
    std::fs::write(lab.h.workspace_root.join("e03-ws/release"), "").unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(lab.h.spawn_count(), spawns);
    assert!(!lab.file_exists("A.txt"));
}

/// A decision that could not be stored is not reported as made; this process refuses anyway.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revocation_that_cannot_be_stored_says_so() {
    let lab = lab().await;
    let mallory = r2c_other_login(&lab.h, "mallory").await;
    r2b_sql(
        &lab.h,
        "DEFINE EVENT boom ON revocation WHEN true THEN { THROW 'injected' };",
    )
    .await;
    let (s, v) = revoke(&lab.h, &lab.cookie, "mallory").await;
    assert!(s >= 500, "{s} {v}");
    assert_eq!(get(&lab.h, &mallory, "/sessions").await.0, 403);
}
