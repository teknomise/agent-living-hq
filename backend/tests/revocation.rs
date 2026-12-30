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
    let mut lab = lab_with_owners("mallory").await;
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

/// Owners besides the initial one, each with a token to log in with.
async fn lab_with_owners(owners: &str) -> Lab {
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_TOKENS", "mallory:static-token-of-mallory".into()));
    lab.h
        .server_env
        .push(("AHQ_OWNER_PRINCIPALS", owners.to_string()));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    lab
}

/// T23: nobody would be left to decide anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_owner_cannot_be_revoked() {
    // `ghost` is named as an owner but has no way to log in, so it is nobody.
    let mut lab = lab_with_owners("ghost").await;
    let (s, v) = revoke(&lab.h, &lab.cookie, "owner").await;
    assert_eq!((s, code(&v)), (409, "LAST_OWNER"), "{v}");
    assert_eq!(get(&lab.h, &lab.cookie, "/sessions").await.0, 200);
    lab.h.restart_server_sigkill().await;
    let owner = lab.h.login().await;
    assert_eq!(get(&lab.h, &owner, "/sessions").await.0, 200);
    let (_, v) = get(&lab.h, &owner, "/admin/revocations").await;
    assert_eq!(v["revocations"], json!([]), "{v}");
    // Who is no owner can still leave.
    let eve = r2c_other_login(&lab.h, "eve").await;
    assert_eq!(revoke(&lab.h, &eve, "eve").await.0, 200);
}

/// T24: two owners cannot take each other, or themselves, away at the same moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_owners_cannot_leave_nobody() {
    for crosswise in [true, false] {
        let mut lab = lab_with_owners("mallory").await;
        let mallory = r2c_other_login(&lab.h, "mallory").await;
        let (of_owner, of_mallory) = if crosswise {
            ("mallory", "owner")
        } else {
            ("owner", "mallory")
        };
        let (a, b) = tokio::join!(
            revoke(&lab.h, &lab.cookie, of_owner),
            revoke(&lab.h, &mallory, of_mallory)
        );
        let made = [&a, &b].iter().filter(|r| r.0 == 200).count();
        assert_eq!(made, 1, "crosswise={crosswise} {a:?} {b:?}");
        lab.h.restart_server_sigkill().await;
        let bearer = [(
            "authorization".to_string(),
            "Bearer static-token-of-mallory".to_string(),
        )];
        let (m, _, _) = raw(lab.h.port, "GET", "/me", None, &bearer).await.unwrap();
        let body = json!({"principal": "owner", "password": OWNER_PASSWORD});
        let (o, _, _) = raw(lab.h.port, "POST", "/auth/login", Some(&body), &[])
            .await
            .unwrap();
        assert!(
            (m == 200) != (o == 200),
            "crosswise={crosswise}: mallory {m}, owner {o}"
        );
    }
}

/// An owner whose only token is past its time cannot log in, so does not count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_token_is_no_way_to_log_in() {
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_TOKENS", "mallory:static-token-of-mallory:1000".into()));
    lab.h
        .server_env
        .push(("AHQ_OWNER_PRINCIPALS", "mallory".to_string()));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let (s, v) = revoke(&lab.h, &lab.cookie, "owner").await;
    assert_eq!((s, code(&v)), (409, "LAST_OWNER"), "{v}");
}

/// A decision that is stored but that this process has not acted on (the answer was lost, or the
/// Control Plane was interrupted between the two) is enforced all the same, by the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_revocation_is_enforced_without_being_told() {
    let lab = lab_with_owners("mallory").await;
    let ask = |port| async move {
        let headers = [(
            "authorization".to_string(),
            "Bearer static-token-of-mallory".to_string(),
        )];
        raw(port, "GET", "/sessions", None, &headers)
            .await
            .expect("http")
            .0
    };
    assert_eq!(ask(lab.h.port).await, 200);
    r2b_sql(
        &lab.h,
        "CREATE revocation SET principal='mallory', revoked_by='owner', revoked_ms=1;",
    )
    .await;
    assert_eq!(ask(lab.h.port).await, 403, "the token still works");
    // The login of the other account was never ended by anyone here: the server finds out itself.
    r2b_sql(
        &lab.h,
        "CREATE revocation SET principal='owner', revoked_by='mallory', revoked_ms=2;",
    )
    .await;
    let (s, _, text) = raw(
        lab.h.port,
        "POST",
        "/auth/login",
        Some(&json!({"principal": "owner", "password": OWNER_PASSWORD})),
        &[],
    )
    .await
    .expect("login");
    assert_eq!(s, 403, "a password still signs in: {text}");
    let t0 = Instant::now();
    loop {
        let (s, _) = get(&lab.h, &lab.cookie, "/sessions").await;
        if s == 401 || s == 403 {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "still served: {s}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
