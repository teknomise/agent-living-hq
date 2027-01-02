//! E05 Batch 5.1: what a login protects stays protected. A logout is only a logout when the stored
//! login has ended, a socket lives no longer than the right it was opened with, and a page that
//! still shows another account cannot act as the account the browser holds now.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(port: u16, cookie: &str, path: &str) -> Result<Ws, String> {
    let mut request = format!("ws://127.0.0.1:{port}{path}")
        .into_client_request()
        .map_err(|e| e.to_string())?;
    request
        .headers_mut()
        .insert("cookie", format!("ahq_session={cookie}").parse().unwrap());
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(ws, _)| ws)
        .map_err(|e| e.to_string())
}

async fn first(ws: &mut Ws) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(20), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                return serde_json::from_str(text.as_ref()).unwrap()
            }
            Ok(Some(Ok(_))) => {}
            other => panic!("no first frame: {other:?}"),
        }
    }
}

/// Everything still received until the server ends the stream; panics if it stays open.
async fn until_closed(ws: &mut Ws, secs: u64) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut frames = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Err(_) => panic!(
                "the stream is still open after {secs}s: {} frames",
                frames.len()
            ),
            Ok(Some(Ok(Message::Text(text)))) => {
                frames.push(serde_json::from_str(text.as_ref()).unwrap())
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) => return frames,
            Ok(Some(Ok(_))) => {}
        }
    }
}

/// Reads what was sent so far, until the stream is quiet for a moment: what arrives later is new.
async fn caught_up(ws: &mut Ws) {
    let quiet = Duration::from_millis(500);
    while tokio::time::timeout(quiet, ws.next()).await.is_ok() {}
}

/// Reads a stream as it arrives, until the server ends it. Each frame keeps the moment it was read,
/// so a frame that was queued before a change is not taken for one sent after it.
fn listen(mut ws: Ws, secs: u64) -> tokio::task::JoinHandle<Vec<(Instant, Value)>> {
    tokio::spawn(async move {
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut frames = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, ws.next()).await {
                Err(_) => panic!("the stream is still open: {} frames", frames.len()),
                Ok(Some(Ok(Message::Text(text)))) => {
                    frames.push((Instant::now(), serde_json::from_str(text.as_ref()).unwrap()))
                }
                Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) => return frames,
                Ok(Some(Ok(_))) => {}
            }
        }
    })
}

/// What was read later than a moment after `answered`, the answer that ended the right to read.
fn later(frames: Vec<(Instant, Value)>, answered: Instant) -> Vec<Value> {
    let limit = answered + Duration::from_millis(250);
    frames
        .into_iter()
        .filter(|(at, _)| *at > limit)
        .map(|(_, f)| f)
        .collect()
}

/// Frames that carry nothing of the account.
fn says_nothing(frames: &[Value]) -> bool {
    frames
        .iter()
        .all(|f| matches!(f["kind"].as_str(), Some("ping" | "revoked")))
}

fn page_headers(port: u16, cookie: &str) -> Vec<(String, String)> {
    let host = format!("127.0.0.1:{port}");
    vec![
        ("cookie".into(), format!("ahq_session={cookie}")),
        ("x-ahq-csrf".into(), "1".into()),
        ("host".into(), host.clone()),
        ("origin".into(), format!("http://{host}")),
    ]
}

async fn send(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
) -> (u16, String, Value) {
    let (s, head, text) = raw(port, method, path, body, headers).await.unwrap();
    (
        s,
        head.to_lowercase(),
        serde_json::from_str(&text).unwrap_or(Value::Null),
    )
}

async fn logout(port: u16, cookie: &str) -> (u16, String, Value) {
    send(
        port,
        "POST",
        "/auth/logout",
        None,
        &page_headers(port, cookie),
    )
    .await
}

async fn me(h: &Harness, cookie: &str) -> (u16, Value) {
    h.call(cookie, "GET", "/me", None).await
}

/// The Executor session of the running attempt: what `/ws` is opened for.
async fn execution_of(lab: &Lab, sid: &str) -> String {
    until("a running attempt", 20, || async {
        let v = lab.get(sid).await;
        v["attempts"][0]["executor_session_id"]
            .as_str()
            .map(String::from)
    })
    .await
}

fn live(id: &str) -> String {
    format!("/ws?session_id={id}")
}

/// T02: a page of another origin, or a request without the header, ends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_needs_the_csrf_header_and_our_origin() {
    let lab = lab().await;
    let port = lab.h.port;
    let bare = [("cookie".to_string(), format!("ahq_session={}", lab.cookie))];
    let (s, head, v) = send(port, "POST", "/auth/logout", None, &bare).await;
    assert_eq!((s, code(&v)), (403, "CSRF_FAILED"), "{v}");
    assert!(!head.contains("set-cookie"), "{head}");
    let mut foreign = page_headers(port, &lab.cookie);
    foreign.retain(|(k, _)| k != "origin");
    foreign.push(("origin".into(), "http://evil.example".into()));
    let (s, _, v) = send(port, "POST", "/auth/logout", None, &foreign).await;
    assert_eq!((s, code(&v)), (403, "CSRF_FAILED"), "{v}");
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 200, "still signed in");
}

/// T01, T08, T09: the login ends, the cookie goes, both streams close and say nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_ends_the_login_and_both_streams() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-auth-0001").await;
    let exec = execution_of(&lab, &sid).await;
    let mut one = open(lab.h.port, &lab.cookie, &live(&exec)).await.unwrap();
    let mut all = open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .unwrap();
    let snapshot = first(&mut one).await;
    assert_eq!(snapshot["principal"], "owner", "{snapshot}");
    first(&mut all).await;
    let one = listen(one, 15);
    let all = listen(all, 15);

    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    let answered = Instant::now();
    assert_eq!((s, &v["logged_out"]), (200, &json!(true)), "{v}");
    assert!(head.contains("max-age=0"), "{head}");
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
    let after = later(one.await.expect("the session stream closes"), answered);
    assert!(
        says_nothing(&after),
        "the session stream went on: {after:?}"
    );
    let after = later(all.await.expect("the workspace stream closes"), answered);
    assert!(says_nothing(&after), "{after:?}");
    assert!(open(lab.h.port, &lab.cookie, &live(&exec)).await.is_err());
    // Asked again, it is still done: a browser that lost the answer may repeat it.
    assert_eq!(logout(lab.h.port, &lab.cookie).await.0, 200);
}

/// T03: the stored login could not be ended. Nothing says it was, this process refuses the
/// login anyway, and the same request finishes the job once the database takes writes again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_that_cannot_be_stored_says_so_and_can_be_repeated() {
    let lab = lab().await;
    let mut all = open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .unwrap();
    first(&mut all).await;
    r2b_sql(
        &lab.h,
        "DEFINE EVENT boom ON auth_session WHEN true THEN { THROW 'injected' };",
    )
    .await;

    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, code(&v)), (503, "LOGOUT_UNCONFIRMED"), "{v}");
    assert_ne!(v["logged_out"], json!(true), "{v}");
    assert!(
        !head.contains("set-cookie"),
        "the cookie stays for the retry: {head}"
    );
    let (s, v) = me(&lab.h, &lab.cookie).await;
    assert_eq!((s, code(&v)), (401, "LOGOUT_UNCONFIRMED"), "{v}");
    assert!(says_nothing(&until_closed(&mut all, 8).await));

    r2b_sql(&lab.h, "REMOVE EVENT boom ON auth_session;").await;
    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, &v["logged_out"]), (200, &json!(true)), "{v}");
    assert!(head.contains("max-age=0"), "{head}");
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
}

/// T03: with no database at all, nothing is reported as done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_without_a_database_is_not_a_logout() {
    let mut lab = lab().await;
    let mut db = lab.h.surreal.take().unwrap();
    db.kill().await.unwrap();
    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, code(&v)), (503, "LOGOUT_UNCONFIRMED"), "{v}");
    assert!(!head.contains("set-cookie"), "{head}");
}

/// T10: a login that runs out closes what it opened.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_login_closes_both_streams() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-auth-0002").await;
    let exec = execution_of(&lab, &sid).await;
    let soon = agent_hq_backend::events::now_ms() + 3_000;
    r2b_sql(
        &lab.h,
        &format!("UPDATE auth_session SET expires_ms={soon};"),
    )
    .await;
    let mut one = open(lab.h.port, &lab.cookie, &live(&exec)).await.unwrap();
    let mut all = open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .unwrap();
    first(&mut one).await;
    first(&mut all).await;
    until_closed(&mut one, 12).await;
    until_closed(&mut all, 12).await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
}

/// T08 for a change made beside this process: the row is ended in the database only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_ended_in_the_database_closes_the_session_stream() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-auth-0003").await;
    let exec = execution_of(&lab, &sid).await;
    let mut one = open(lab.h.port, &lab.cookie, &live(&exec)).await.unwrap();
    first(&mut one).await;
    r2b_sql(&lab.h, "UPDATE auth_session SET revoked=true;").await;
    until_closed(&mut one, 6).await;
}

/// T11, T12, T18: a reader whose account is revoked hears nothing more of the session it was let
/// into, and the owner's own stream goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_reader_is_cut_off_and_the_owner_is_not() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-auth-0004").await;
    let exec = execution_of(&lab, &sid).await;
    let eve = r2c_other_login(&lab.h, "eve").await;
    assert!(open(lab.h.port, &eve, &live(&exec)).await.is_err());
    let grant = json!({"session_id": exec, "principal": "eve"});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/admin/grant", Some(&grant))
        .await;
    assert_eq!(s, 200, "{v}");
    let mut theirs = open(lab.h.port, &eve, &live(&exec)).await.unwrap();
    let mut mine = open(lab.h.port, &lab.cookie, &live(&exec)).await.unwrap();
    assert_eq!(first(&mut theirs).await["principal"], "eve");
    first(&mut mine).await;
    let theirs = listen(theirs, 15);

    let (s, v) = lab
        .h
        .call(
            &lab.cookie,
            "POST",
            "/admin/revoke",
            Some(&json!({"principal": "eve"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let answered = Instant::now();
    let after = later(theirs.await.expect("their stream closes"), answered);
    assert!(says_nothing(&after), "{after:?}");
    assert_eq!(me(&lab.h, &eve).await.0, 403);
    assert!(open(lab.h.port, &eve, &live(&exec)).await.is_err());
    caught_up(&mut mine).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(5), first(&mut mine))
            .await
            .is_ok(),
        "the owner's stream goes on"
    );
}

/// T14: a page that still shows another account does not act as the one the cookie is for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_another_account_cannot_act() {
    let lab = lab().await;
    let port = lab.h.port;
    let sid = lab.create(HOLD, "req-auth-0005").await;
    let exec = execution_of(&lab, &sid).await;
    let mut stale = page_headers(port, &lab.cookie);
    stale.push(("x-ahq-principal".into(), "eve".into()));

    let (s, _, v) = send(port, "GET", "/sessions", None, &stale).await;
    assert_eq!((s, code(&v)), (409, "IDENTITY_CHANGED"), "{v}");
    let cancel = format!("/sessions/{sid}/cancel");
    let (s, _, v) = send(port, "POST", &cancel, Some(&json!({})), &stale).await;
    assert_eq!((s, code(&v)), (409, "IDENTITY_CHANGED"), "{v}");
    assert_eq!(lab.get(&sid).await["status"], "running");
    // Nor does its logout end the login of the account that is there now.
    let (s, head, v) = send(port, "POST", "/auth/logout", None, &stale).await;
    assert_eq!((s, code(&v)), (409, "IDENTITY_CHANGED"), "{v}");
    assert!(!head.contains("set-cookie"), "{head}");
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 200);

    for path in [
        "/ws/workspace?principal=eve".to_string(),
        format!("{}&principal=eve", live(&exec)),
    ] {
        assert!(open(port, &lab.cookie, &path).await.is_err(), "{path}");
    }
    open(port, &lab.cookie, "/ws/workspace?principal=owner")
        .await
        .expect("the account it shows");
    // The parameter only says what the page shows: it signs nobody in and gives nothing.
    for path in [
        "/ws/workspace?principal=owner".to_string(),
        format!("{}&principal=owner", live(&exec)),
    ] {
        assert!(open(port, "nobody", &path).await.is_err(), "{path}");
    }
    let eve = r2c_other_login(&lab.h, "eve").await;
    let theirs = format!("{}&principal=owner", live(&exec));
    assert!(open(port, &eve, &theirs).await.is_err(), "{theirs}");
    let mut as_eve = open(port, &eve, "/ws/workspace").await.unwrap();
    assert_eq!(first(&mut as_eve).await["principal"], "eve");
    let mut same = page_headers(port, &lab.cookie);
    same.push(("x-ahq-principal".into(), "owner".into()));
    assert_eq!(send(port, "GET", "/sessions", None, &same).await.0, 200);
}

/// T06: signing in over another account ends the login that the browser throws away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_login_ends_the_one_it_replaces() {
    let lab = lab().await;
    let eve = r2c_other_login(&lab.h, "eve").await;
    let mut theirs = open(lab.h.port, &eve, "/ws/workspace").await.unwrap();
    first(&mut theirs).await;
    let body = json!({"principal": "owner", "password": OWNER_PASSWORD});
    let carried = [("cookie".to_string(), format!("ahq_session={eve}"))];
    let (s, _, v) = send(lab.h.port, "POST", "/auth/login", Some(&body), &carried).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(me(&lab.h, &eve).await.0, 401);
    assert!(says_nothing(&until_closed(&mut theirs, 8).await));
}

/// T15, T16: logging out ends a login, not the work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_work_goes_on_after_a_logout() {
    let mut lab = lab().await;
    let running = lab.create(HOLD, "req-auth-0006").await;
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-auth-0007").await;
    assert!([201, 202].contains(&s), "{s} {v}");
    let queued = v["id"].as_str().unwrap().to_string();
    execution_of(&lab, &running).await;
    let spawns = lab.h.spawn_count();
    assert_eq!(logout(lab.h.port, &lab.cookie).await.0, 200);
    tokio::time::sleep(Duration::from_secs(3)).await;

    lab.cookie = lab.h.login().await;
    let v = lab.get(&running).await;
    assert_eq!(v["status"], "running", "{v}");
    assert_eq!(v["workspace_reservation"]["state"], "held", "{v}");
    assert_eq!(lab.get(&queued).await["status"], "queued");
    assert_eq!(lab.h.spawn_count(), spawns);
    // The same work is the caller's to end, and what waited behind it then runs.
    let (s, v) = lab.post(&running, "cancel", json!({})).await;
    assert_eq!(s, 200, "{v}");
    lab.completed(&queued).await;
}

/// A logout that ends nothing must not touch the cookie: its answer may arrive after the browser
/// has been given a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_that_ends_nothing_leaves_the_cookie_alone() {
    let lab = lab().await;
    for cookie in ["0123456789abcdef-nobody", lab.cookie.as_str()] {
        if cookie == lab.cookie {
            assert_eq!(logout(lab.h.port, cookie).await.0, 200);
        }
        let (s, head, v) = logout(lab.h.port, cookie).await;
        assert_eq!((s, &v["logged_out"]), (200, &json!(true)), "{v}");
        assert!(!head.contains("set-cookie"), "{cookie}: {head}");
    }
}

/// The write of a logout took effect although this process was never told: the login is over, and
/// must not go on being reported as a logout that is not confirmed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_ended_meanwhile_is_no_longer_an_unconfirmed_logout() {
    let lab = lab().await;
    r2b_sql(
        &lab.h,
        "DEFINE EVENT boom ON auth_session WHEN true THEN { THROW 'injected' };",
    )
    .await;
    assert_eq!(logout(lab.h.port, &lab.cookie).await.0, 503);
    r2b_sql(
        &lab.h,
        "REMOVE EVENT boom ON auth_session; UPDATE auth_session SET revoked=true;",
    )
    .await;
    assert_eq!(logout(lab.h.port, &lab.cookie).await.0, 200);
    let (s, v) = me(&lab.h, &lab.cookie).await;
    assert_eq!((s, code(&v)), (401, "SESSION_INVALID"), "{v}");
}

fn hash_of(token: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

/// The folder in which the Control Plane keeps the logouts the database has not taken.
fn kept_dir(h: &Harness) -> PathBuf {
    h.state_dir.join("cp")
}

fn kept_text(h: &Harness) -> String {
    let Ok(entries) = std::fs::read_dir(kept_dir(h)) else {
        return String::new();
    };
    entries
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect()
}

async fn stored_as_revoked(h: &Harness, token: &str) -> bool {
    let q = format!(
        "SELECT VALUE revoked FROM auth_session WHERE token_hash='{}';",
        hash_of(token)
    );
    let rows: Vec<bool> = ask_db(h, &q).await.take(0).unwrap();
    rows == [true]
}

const NO_WRITES: &str = "DEFINE EVENT boom ON auth_session WHEN true THEN { THROW 'injected' };";
const WRITES_AGAIN: &str = "REMOVE EVENT boom ON auth_session;";

/// T01: what the database confirmed holds across a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_confirmed_logout_stays_after_a_restart() {
    let mut lab = lab().await;
    assert_eq!(logout(lab.h.port, &lab.cookie).await.0, 200);
    lab.h.restart_server_sigkill().await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
}

/// T02, T04, T05, T06: the write failed, the process restarts, the database comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_the_database_did_not_take_survives_a_restart() {
    let mut lab = lab().await;
    let eve = r2c_other_login(&lab.h, "eve").await;
    r2b_sql(&lab.h, NO_WRITES).await;
    let (s, _, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, code(&v)), (503, "LOGOUT_UNCONFIRMED"), "{v}");
    assert_eq!(
        v["held"], true,
        "kept where a restart does not lose it: {v}"
    );
    let kept = kept_text(&lab.h);
    assert!(kept.contains(&hash_of(&lab.cookie)), "{kept}");
    assert!(
        !kept.contains(&lab.cookie),
        "the token itself is not written"
    );

    lab.h.restart_server_sigkill().await;
    let (s, v) = me(&lab.h, &lab.cookie).await;
    assert_eq!((s, code(&v)), (401, "LOGOUT_UNCONFIRMED"), "{v}");
    assert!(open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .is_err());
    assert_eq!(me(&lab.h, &eve).await.0, 200, "nobody else is signed out");

    // The database takes writes again: the logout is finished without anybody asking.
    r2b_sql(&lab.h, WRITES_AGAIN).await;
    until("the stored login ends", 20, || async {
        stored_as_revoked(&lab.h, &lab.cookie).await.then_some(())
    })
    .await;
    until("nothing is left to keep", 20, || async {
        (!kept_text(&lab.h).contains(&hash_of(&lab.cookie))).then_some(())
    })
    .await;
    lab.h.restart_server_sigkill().await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
    assert_eq!(me(&lab.h, &eve).await.0, 200);
}

/// T03: the process dies after it took the request and before the database answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_cut_off_by_a_crash_still_holds() {
    let mut lab = lab().await;
    let db = lab.h.surreal.as_ref().unwrap().id().unwrap() as i32;
    assert_eq!(unsafe { libc::kill(db, libc::SIGSTOP) }, 0);
    let port = lab.h.port;
    let cookie = lab.cookie.clone();
    let asked = tokio::spawn(async move {
        let headers = page_headers(port, &cookie);
        raw(port, "POST", "/auth/logout", None, &headers).await
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!asked.is_finished(), "the database does not answer");
    if let Some(mut child) = lab.h.server.take() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    assert_eq!(unsafe { libc::kill(db, libc::SIGCONT) }, 0);
    let _ = asked.await;
    lab.h.spawn_server().await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
    until("the stored login ends", 20, || async {
        stored_as_revoked(&lab.h, &lab.cookie).await.then_some(())
    })
    .await;
}

/// No store takes it: nothing is confirmed, and the answer says the protection is not durable.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_nothing_can_store_says_how_little_it_holds() {
    let mut lab = lab().await;
    let blocked = lab.h.state_dir.join("a-file");
    std::fs::write(&blocked, "x").unwrap();
    lab.h
        .server_env
        .push(("AHQ_STATE_DIR", blocked.join("no").display().to_string()));
    lab.h.restart_server_sigkill().await;
    r2b_sql(&lab.h, NO_WRITES).await;
    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, code(&v)), (503, "LOGOUT_UNCONFIRMED"), "{v}");
    assert_eq!(v["held"], false, "{v}");
    assert!(!head.contains("set-cookie"), "{head}");
    assert_eq!(
        me(&lab.h, &lab.cookie).await.0,
        401,
        "refused while it runs"
    );
}

/// T07: after the list overflowed, every login older than that moment is refused, also by the next
/// process; signing in again works.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn logins_from_before_an_overflow_are_refused() {
    let mut lab = lab().await;
    let dir = kept_dir(&lab.h);
    std::fs::create_dir_all(&dir).unwrap();
    let now = agent_hq_backend::events::now_ms();
    std::fs::write(
        dir.join("logouts-e03ns-e03.json"),
        json!({"cutoff_ms": now, "ended": {}}).to_string(),
    )
    .unwrap();
    r2b_sql(&lab.h, NO_WRITES).await;
    lab.h.restart_server_sigkill().await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
    r2b_sql(&lab.h, WRITES_AGAIN).await;
    until("the older logins end in the database", 20, || async {
        stored_as_revoked(&lab.h, &lab.cookie).await.then_some(())
    })
    .await;
    let fresh = lab.h.login().await;
    assert_eq!(me(&lab.h, &fresh).await.0, 200);
}

/// T08, T09, T10: one workspace is taken from its account. The account, its login and its other
/// workspace stay; the work keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workspace_taken_away_closes_it_and_nothing_else() {
    let lab = lab().await;
    let other = lab.workspace("b-ws").await;
    let (s, v) = lab.try_create(&other, ONE, "req-auth-0101").await;
    assert_eq!(s, 201, "{v}");
    let b = v["id"].as_str().unwrap().to_string();
    lab.completed(&b).await;
    let a = lab.create(ASK, "req-auth-0102").await;
    let exec = execution_of(&lab, &a).await;
    let asked = until("a permission to answer", 30, || async {
        let (_, v) = lab.h.call(&lab.cookie, "GET", "/attention", None).await;
        let items = v["items"].as_array()?;
        let it = items
            .iter()
            .find(|i| i["session_id"] == a && i["kind"] == "permission")?;
        Some(it["id"].as_str()?.to_string())
    })
    .await;
    let rid = lab.get(&a).await["pending_permissions"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let eve = r2c_other_login(&lab.h, "eve").await;
    let grant = json!({"session_id": exec, "principal": "eve"});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/admin/grant", Some(&grant))
        .await;
    assert_eq!(s, 200, "{v}");

    let mut one = open(lab.h.port, &lab.cookie, &live(&exec)).await.unwrap();
    let mut theirs = open(lab.h.port, &eve, &live(&exec)).await.unwrap();
    let mut all = open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .unwrap();
    first(&mut one).await;
    first(&mut theirs).await;
    let told = first(&mut all).await;
    assert_eq!(told["sessions"].as_array().unwrap().len(), 2, "{told}");

    r2b_sql(
        &lab.h,
        &format!(
            "UPDATE workspace SET owner_principal='nobody' WHERE meta::id(id)='{}';",
            lab.wid
        ),
    )
    .await;

    // T09: the streams of A end, and the account's stream no longer carries A.
    until_closed(&mut one, 8).await;
    until_closed(&mut theirs, 8).await;
    let fresh = loop {
        let frame = tokio::time::timeout(Duration::from_secs(8), first(&mut all))
            .await
            .expect("told again");
        if frame["kind"] == "snapshot" {
            break frame;
        }
    };
    let text = fresh.to_string();
    assert!(!text.contains(&a), "{text}");
    assert!(text.contains(&b), "{text}");
    assert!(open(lab.h.port, &lab.cookie, &live(&exec)).await.is_err());

    // T08: B and the account are as before.
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 200);
    lab.get(&b).await;
    let (_, list) = lab.h.call(&lab.cookie, "GET", "/sessions", None).await;
    let list = list.to_string();
    assert!(list.contains(&b) && !list.contains(&a), "{list}");
    let (_, items) = lab.h.call(&lab.cookie, "GET", "/attention", None).await;
    assert!(!items.to_string().contains(&a), "{items}");

    // T10: nothing can be read or done in A.
    for (method, path, body) in [
        ("GET", format!("/sessions/{a}"), None),
        ("GET", format!("/sessions/{a}/commands"), None),
        ("GET", format!("/sessions/{a}/continuity"), None),
        ("GET", "/requests/req-auth-0102".into(), None),
        ("POST", format!("/sessions/{a}/cancel"), Some(json!({}))),
        (
            "POST",
            format!("/sessions/{a}/messages"),
            Some(json!({"prompt": "x", "client_request_id": "req-auth-0103"})),
        ),
        (
            "POST",
            format!("/sessions/{a}/permissions/{rid}/reply"),
            Some(json!({"decision": "once"})),
        ),
        ("GET", format!("/attention/{asked}"), None),
        (
            "POST",
            format!("/attention/{asked}/respond"),
            Some(json!({"action": "approve_once"})),
        ),
        ("GET", format!("/executions/{exec}"), None),
        (
            "POST",
            format!("/executions/{exec}/cancel"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/executions/{exec}/input"),
            Some(json!({"data": "x"})),
        ),
    ] {
        let (s, v) = lab.h.call(&lab.cookie, method, &path, body.as_ref()).await;
        assert_eq!(s, 403, "{method} {path}: {v}");
    }
    assert_eq!(lab.try_create(&lab.wid, ONE, "req-auth-0104").await.0, 403);
    // Review B2: nor does repeating the request that made the session tell it again.
    let (s, v) = lab.try_create(&lab.wid, ASK, "req-auth-0102").await;
    assert_eq!(s, 403, "{v}");

    // E05.5.2 (S4): what the former owner left running in A is stopped; B is not touched.
    until("the work in A is stopped", 30, || async {
        let q = format!("SELECT VALUE phase FROM execution_attempt WHERE sid='{a}';");
        let phase: Vec<String> = ask_db(&lab.h, &q).await.take(0).unwrap();
        (phase == ["CANCELLED"]).then_some(())
    })
    .await;
    assert_eq!(lab.get(&b).await["status"], "completed");
}

/// Review S1: the browser goes away while the database does not answer. The logout still holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_whose_browser_goes_away_still_holds() {
    let lab = lab().await;
    let db = lab.h.surreal.as_ref().unwrap().id().unwrap() as i32;
    assert_eq!(unsafe { libc::kill(db, libc::SIGSTOP) }, 0);
    let port = lab.h.port;
    let cookie = lab.cookie.clone();
    let asked = tokio::spawn(async move {
        let headers = page_headers(port, &cookie);
        raw(port, "POST", "/auth/logout", None, &headers).await
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    asked.abort();
    let _ = asked.await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(unsafe { libc::kill(db, libc::SIGCONT) }, 0);
    until("the stored login ends", 30, || async {
        stored_as_revoked(&lab.h, &lab.cookie).await.then_some(())
    })
    .await;
    assert_eq!(me(&lab.h, &lab.cookie).await.0, 401);
}

/// Review S2: a session further back than the stream's window is taken away too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workspace_taken_away_is_noticed_for_sessions_further_back() {
    let lab = lab().await;
    let other = lab.workspace("b-ws").await;
    let (s, v) = lab.try_create(&other, ONE, "req-auth-0201").await;
    assert_eq!(s, 201, "{v}");
    let old = v["id"].as_str().unwrap().to_string();
    lab.completed(&old).await;
    // Sixty newer ones in workspace A: the old one of B is beyond the window of fifty.
    r2b_sql(
        &lab.h,
        &format!(
            "LET $s = (SELECT * FROM agent_session WHERE sid='{old}')[0]; \
             FOR $i IN 1..=60 {{ CREATE agent_session CONTENT object::extend($s, {{ \
               id: rand::ulid(), sid: string::concat('ses-copy-', <string>$i), \
               client_request_id: string::concat('req-copy-', <string>$i), \
               workspace_id: '{}', created_ms: $s.created_ms + $i }}); }};",
            lab.wid
        ),
    )
    .await;
    let mut all = open(lab.h.port, &lab.cookie, "/ws/workspace")
        .await
        .unwrap();
    let told = first(&mut all).await;
    assert!(!told.to_string().contains(&old), "beyond the window");
    let (_, older) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!(
                "/sessions?limit=50&before={}",
                told["next"].as_str().unwrap()
            ),
            None,
        )
        .await;
    assert!(older.to_string().contains(&old), "{older}");
    r2b_sql(
        &lab.h,
        &format!("UPDATE workspace SET owner_principal='nobody' WHERE meta::id(id)='{other}';"),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(8), async {
        while first(&mut all).await["kind"] != "snapshot" {}
    })
    .await
    .expect("told the whole again");
}

/// Review R5: no room for it and no database to ask: nothing was done, and that is the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_logout_there_is_no_room_for_is_not_said_to_be_refused() {
    let mut lab = lab().await;
    let dir = kept_dir(&lab.h);
    std::fs::create_dir_all(&dir).unwrap();
    let until = agent_hq_backend::events::now_ms() + 1_000_000;
    let unknown: serde_json::Map<String, Value> = (0..agent_hq_backend::logout_hold::CAP)
        .map(|i| (format!("junk{i}"), json!(until)))
        .collect();
    std::fs::write(
        dir.join("logouts-e03ns-e03.json"),
        json!({"cutoff_ms": null, "ended": {}, "unknown": unknown}).to_string(),
    )
    .unwrap();
    lab.h.restart_server_sigkill().await;
    // At once: the database is gone before the waiting logouts are offered to it.
    let mut db = lab.h.surreal.take().unwrap();
    db.kill().await.unwrap();
    let (s, head, v) = logout(lab.h.port, &lab.cookie).await;
    assert_eq!((s, code(&v)), (503, "JOURNAL_UNAVAILABLE"), "{v}");
    assert!(!head.contains("set-cookie"), "{head}");
}
