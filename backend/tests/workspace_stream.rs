//! E05.02 and E05.04: one state for every mode, pushed. The list and the stream describe the same
//! sessions with the same counts, a change is told without anyone selecting the session, and what
//! is shown of one account is nobody else's.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(port: u16, cookie: &str) -> Result<Ws, String> {
    let url = format!("ws://127.0.0.1:{port}/ws/workspace");
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    request
        .headers_mut()
        .insert("cookie", format!("ahq_session={cookie}").parse().unwrap());
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(ws, _)| ws)
        .map_err(|e| e.to_string())
}

/// What a browser makes of the stream. Panics on a gap in the numbers.
struct Browser {
    ws: Ws,
    seq: u64,
    sessions: std::collections::BTreeMap<String, Value>,
    counts: Value,
    attention: Value,
}

impl Browser {
    async fn connect(port: u16, cookie: &str) -> Browser {
        let mut b = Browser {
            ws: open(port, cookie).await.expect("stream"),
            seq: 0,
            sessions: Default::default(),
            counts: Value::Null,
            attention: Value::Null,
        };
        b.until("snapshot", |b| b.seq > 0).await;
        b
    }

    /// The next frame, or None when the server ended the stream.
    async fn frame(&mut self) -> Option<Value> {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(30), self.ws.next())
                .await
                .expect("the stream is silent");
            match next {
                Some(Ok(Message::Text(text))) => {
                    return Some(serde_json::from_str(text.as_ref()).unwrap())
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
                Some(Ok(_)) => {}
            }
        }
    }

    async fn until(&mut self, what: &str, ok: impl Fn(&Browser) -> bool) {
        let t0 = Instant::now();
        while !ok(self) {
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "timeout: {what}: {} {:?}",
                self.counts,
                self.sessions
                    .values()
                    .map(|s| &s["status"])
                    .collect::<Vec<_>>()
            );
            let f = self.frame().await.expect("the stream ended");
            if f["kind"] == "ping" {
                continue;
            }
            let seq = f["seq"].as_u64().expect("numbered");
            assert_eq!(seq, self.seq + 1, "a number is missing: {f}");
            self.seq = seq;
            for s in f["sessions"].as_array().into_iter().flatten() {
                self.sessions
                    .insert(s["id"].as_str().unwrap().to_string(), s.clone());
            }
            if !f["counts"].is_null() {
                self.counts = f["counts"].clone();
            }
            if !f["attention"].is_null() {
                self.attention = f["attention"].clone();
            }
        }
    }

    fn status(&self, sid: &str) -> &str {
        self.sessions
            .get(sid)
            .and_then(|s| s["status"].as_str())
            .unwrap_or("")
    }

    fn asking(&self, sid: &str) -> Vec<&Value> {
        self.sessions
            .get(sid)
            .and_then(|s| s["attention"].as_array())
            .map(|a| a.iter().collect())
            .unwrap_or_default()
    }
}

async fn list(lab: &Lab, query: &str) -> Value {
    let path = format!("/sessions{query}");
    let (s, v) = lab.h.call(&lab.cookie, "GET", &path, None).await;
    assert_eq!(s, 200, "{v}");
    v
}

/// T02, T11, T12: nobody asks for the session; it is told anyway, and the counts are the list's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_and_a_request_are_pushed() {
    let lab = lab().await;
    let mut browser = Browser::connect(lab.h.port, &lab.cookie).await;
    assert_eq!(browser.counts["total"], 0);
    let sid = lab.create(ASK, "req-stream-0001").await;
    browser
        .until("the request", |b| !b.asking(&sid).is_empty())
        .await;
    let item = browser.asking(&sid)[0].clone();
    assert_eq!(item["kind"], "permission", "{item}");
    assert_eq!(browser.counts["needs_you"], 1);
    let shown = &browser.attention["items"][0];
    assert_eq!(shown["session_id"], sid.as_str(), "{shown}");
    assert_eq!(
        shown["actions"],
        json!(["approve_once", "reject"]),
        "{shown}"
    );
    let session = &browser.sessions[&sid];
    assert_eq!(session["objective"].as_str(), Some(ASK));
    assert!(
        session.get("attempts").is_none(),
        "no transcript in a summary"
    );
    assert_eq!(list(&lab, "").await["counts"], browser.counts);

    let id = item["id"].as_str().unwrap();
    let path = format!("/attention/{id}/respond");
    let answer = json!({"action": "approve_once"});
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&answer)).await;
    assert_eq!(s, 200, "{v}");
    browser
        .until("answered and done", |b| {
            b.status(&sid) == "completed" && b.asking(&sid).is_empty()
        })
        .await;
    assert_eq!(browser.counts["needs_you"], 0);
    assert_eq!(list(&lab, "").await["counts"], browser.counts);
}

/// T08, T11: a browser that comes back gets the whole state, the same the list gives.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_connection_starts_from_the_whole_state() {
    let lab = lab().await;
    let first = lab.create(HOLD, "req-stream-0002").await;
    let (_, v) = lab.try_create(&lab.wid, ONE, "req-stream-0003").await;
    let second = v["id"].as_str().unwrap().to_string();
    lab.running(&first).await;
    let mut browser = Browser::connect(lab.h.port, &lab.cookie).await;
    browser
        .until("both", |b| {
            b.status(&first) == "running" && b.status(&second) == "queued"
        })
        .await;
    assert_eq!(browser.counts["working"], 1);
    assert_eq!(browser.counts["queued"], 1);
    assert_eq!(browser.sessions[&second]["queue"]["position"], 1);
    let listed = list(&lab, "").await;
    assert_eq!(listed["counts"], browser.counts);
    drop(browser);
    let (status, v) = lab.post(&first, "cancel", json!({})).await;
    assert!([200, 202].contains(&status), "{v}");
    let mut again = Browser::connect(lab.h.port, &lab.cookie).await;
    again
        .until("both done", |b| {
            b.status(&first) == "cancelled" && b.status(&second) == "completed"
        })
        .await;
    assert_eq!(again.sessions.len(), 2);
}

/// T25: pages split the list; they do not split the counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_do_not_change_what_is_counted() {
    let lab = lab().await;
    lab.create(HOLD, "req-stream-0004").await;
    for i in 0..4 {
        lab.try_create(&lab.wid, ONE, &format!("req-stream-01{i:02}"))
            .await;
    }
    let all = list(&lab, "").await;
    let ids = |v: &Value| -> Vec<String> {
        v["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap().to_string())
            .collect()
    };
    let mut seen = Vec::new();
    let mut query = "?limit=2".to_string();
    loop {
        let page = list(&lab, &query).await;
        assert_eq!(page["counts"]["total"], 5, "{page}");
        assert_eq!(page["counts"]["queued"], 4, "{page}");
        assert!(ids(&page).len() <= 2);
        seen.extend(ids(&page));
        match page["next"].as_str() {
            Some(cursor) => query = format!("?limit=2&before={cursor}"),
            None => break,
        }
    }
    assert_eq!(seen, ids(&all));
    // E05 batch 2.1: each session has its number in the order of the account, the same on every
    // page: the first one made is 1.
    let numbers = |v: &Value| -> Vec<(String, i64)> {
        v["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["id"].as_str().unwrap().to_string(),
                    s["ordinal"].as_i64().unwrap_or(0),
                )
            })
            .collect()
    };
    let numbered = numbers(&all);
    assert_eq!(
        numbered.iter().map(|n| n.1).collect::<Vec<_>>(),
        [5, 4, 3, 2, 1],
        "{all}"
    );
    assert_eq!(numbers(&list(&lab, "?limit=2").await), numbered[..2]);
    lab.try_create(&lab.wid, ONE, "req-stream-0199").await;
    assert_eq!(numbers(&list(&lab, "").await)[1..], numbered[..]);
    // A session read on its own carries the same number, so it keeps its name off the list.
    for (sid, n) in &numbered {
        let (status, one) = lab
            .h
            .call(&lab.cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        assert_eq!((status, one["ordinal"].as_i64()), (200, Some(*n)), "{one}");
    }
}

/// T22: another account sees nothing of it, and a logout ends the stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stream_is_the_callers_only() {
    let lab = lab().await;
    lab.create(HOLD, "req-stream-0005").await;
    let eve = r2c_other_login(&lab.h, "eve").await;
    let theirs = Browser::connect(lab.h.port, &eve).await;
    assert!(theirs.sessions.is_empty());
    assert_eq!(theirs.counts["total"], 0);
    assert_eq!(theirs.attention["items"], json!([]));
    assert!(open(lab.h.port, "nonsense").await.is_err());
    let mut mine = Browser::connect(lab.h.port, &lab.cookie).await;
    assert_eq!(mine.sessions.len(), 1);
    let (s, v) = lab.h.call(&lab.cookie, "POST", "/auth/logout", None).await;
    assert_eq!(s, 200, "{v}");
    let t0 = Instant::now();
    while mine.frame().await.is_some() {
        assert!(t0.elapsed() < Duration::from_secs(15), "still streaming");
    }
}

/// T26: a list of 250 sessions is read in a handful of queries, not one per session. The bound is
/// wide (a debug build on a shared host); the p95 target of 300 ms is measured with release builds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_of_250_sessions_does_not_cost_250_queries() {
    let lab = lab().await;
    let sid = lab.create(ONE, "req-stream-bulk").await;
    // The stored status, not only the runtime: the two are written one after the other, and copies
    // of a session still "running" are all open ones, which belong in the window.
    lab.completed(&sid).await;
    r2b_sql(
        &lab.h,
        "LET $s = (SELECT * FROM agent_session)[0]; \
         LET $a = (SELECT * FROM execution_attempt)[0]; \
         FOR $i IN 0..249 { \
           LET $sid = 'ses-bulk-' + <string>$i; \
           CREATE agent_session CONTENT object::extend(object::remove($s, 'id'), \
             {sid: $sid, client_request_id: $sid, created_ms: $s.created_ms - $i - 1}); \
           CREATE execution_attempt CONTENT object::extend(object::remove($a, 'id'), \
             {sid: $sid, attempt_id: $sid + '-a1', command_id: $sid, client_request_id: $sid, \
              executor_session_id: $sid}); \
         };",
    )
    .await;
    let t0 = Instant::now();
    let all = list(&lab, "").await;
    let took = t0.elapsed();
    assert_eq!(all["sessions"].as_array().unwrap().len(), 250);
    assert_eq!(all["counts"]["total"], 250);
    assert!(took < Duration::from_millis(1500), "took {took:?}");
    let browser = Browser::connect(lab.h.port, &lab.cookie).await;
    // What made the window wider, should it ever be: the states and the open attention it saw.
    let mut states = std::collections::BTreeMap::new();
    for v in browser.sessions.values() {
        let asks: Vec<&str> = v["attention"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i["kind"].as_str())
            .collect();
        *states
            .entry(format!("{} {asks:?}", v["status"]))
            .or_insert(0usize) += 1;
    }
    assert_eq!(
        browser.sessions.len(),
        50,
        "the stream sends a window: {states:?}"
    );
    assert_eq!(browser.counts["total"], 250);
}

/// The stream says whose it is, and a session that no longer changes is not sent again just
/// because the Executor was heard from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_does_not_change_is_not_sent_again() {
    let mut lab = lab().await;
    lab.h
        .server_env
        .push(("AHQ_EXECUTOR_HEARTBEAT_MS", "200".to_string()));
    lab.h.restart_server_sigkill().await;
    lab.cookie = lab.h.login().await;
    let sid = lab.create("say hello", "req-stream-quiet").await;

    let mut ws = open(lab.h.port, &lab.cookie).await.expect("stream");
    let first = ws.next().await.expect("frame").expect("frame");
    let first: Value = serde_json::from_str(first.to_text().unwrap()).unwrap();
    assert_eq!(first["principal"], "owner", "{}", first["kind"]);

    lab.completed(&sid).await;
    let mut browser = Browser::connect(lab.h.port, &lab.cookie).await;
    browser
        .until("done", |b| b.status(&sid) == "completed")
        .await;
    // Let what follows the end settle, then listen across many heartbeats.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut resent = Vec::new();
    let listen = Instant::now();
    let mut skip_until = Duration::from_secs(1);
    while listen.elapsed() < Duration::from_secs(12) {
        let f = browser.frame().await.expect("stream");
        if listen.elapsed() < skip_until {
            continue;
        }
        skip_until = Duration::ZERO;
        if f["sessions"].as_array().is_some_and(|a| !a.is_empty()) {
            resent.push(f["sessions"][0].clone());
        }
    }
    assert!(
        resent.is_empty(),
        "sent again {} times: {}",
        resent.len(),
        resent[0]
    );
}

/// Nothing that happens after a logout reaches a stream opened with that login.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_sent_after_a_logout() {
    let mut lab = lab().await;
    let mut old = Browser::connect(lab.h.port, &lab.cookie).await;
    let (s, v) = lab.h.call(&lab.cookie, "POST", "/auth/logout", None).await;
    assert_eq!(s, 200, "{v}");
    lab.cookie = lab.h.login().await;
    lab.create(HOLD, "req-stream-after-logout").await;
    while let Some(frame) = old.frame().await {
        assert_eq!(frame["kind"], "ping", "data after the logout: {frame}");
    }
}

/// E05 batch 3.1: a summary tells what was last asked, cut at 160 characters, so that a list can
/// show it without reading any conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_summary_carries_the_beginning_of_the_latest_instruction() {
    let lab = lab().await;
    let long = format!("{HOLD} {}", "é".repeat(300));
    let sid = lab.create(&long, "req-stream-0301").await;
    let listed = list(&lab, "").await;
    let shown = listed["sessions"][0]["attempt"]["prompt"]
        .as_str()
        .unwrap_or("");
    assert_eq!(
        shown,
        long.chars().take(160).collect::<String>(),
        "{listed}"
    );
    let mut browser = Browser::connect(lab.h.port, &lab.cookie).await;
    browser
        .until("listed", |b| b.sessions.contains_key(&sid))
        .await;
    assert_eq!(browser.sessions[&sid]["attempt"]["prompt"], shown);
}

/// E05 batch 3.2: an instruction says which attempt the sender saw last. A screen that missed a
/// later one is refused, and nothing is run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_instruction_from_a_screen_that_missed_one_is_not_run() {
    let lab = lab().await;
    let sid = lab.create("answer once", "req-stream-0401").await;
    let first = lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;
    let seen = first["attempts"][0]["attempt_id"].as_str().expect("id");
    let path = format!("/sessions/{sid}/messages");
    let say = |id: &str, prompt: &str, after: &str| serde_json::json!({"client_request_id": id, "prompt": prompt, "attempt_id": after});
    let body = say("req-stream-0402", "second", seen);
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&body)).await;
    assert!(s == 200 || s == 201 || s == 202, "{s} {v}");
    lab.h.wait_session(&lab.cookie, &sid, "completed", 30).await;

    let stale = say("req-stream-0403", "third", seen);
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&stale)).await;
    assert_eq!(
        (s, &v["error_code"]),
        (409, &serde_json::json!("STALE_COMMAND")),
        "{v}"
    );
    let (_, v) = lab
        .h
        .call(&lab.cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(v["attempts"].as_array().expect("attempts").len(), 2, "{v}");
    assert_eq!(lab.h.spawn_count(), 2);

    // The answer to the accepted instruction was lost: the same request still gets its result.
    let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&body)).await;
    assert_eq!((s, &v["replayed"]), (200, &serde_json::json!(true)), "{v}");
}

/// E05 batch 4.0, T04: the events of one account carry nothing the provider told another one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_provider_told_one_account_is_in_no_event_of_another() {
    let lab = lab().await;
    std::fs::create_dir_all(lab.h.workspace_root.join("b-ws")).unwrap();
    let cookie = r2c_other_login(&lab.h, "mallory").await;
    let wid = lab.h.register_workspace(&cookie, "b-ws").await;
    let body = json!({"workspace_id": wid, "prompt": ONE, "client_request_id": "req-b04-0001"});
    let (s, v) = lab.h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert_eq!(s, 201, "{v}");
    let theirs = v["id"].as_str().unwrap().to_string();
    lab.h.wait_session(&cookie, &theirs, "completed", 40).await;

    let mut ws = open(lab.h.port, &cookie).await.expect("stream");
    let mine = lab
        .create("PFAIL:free-limit PMSG=private-of-a", "req-b04-0002")
        .await;
    lab.h.wait_session(&lab.cookie, &mine, "failed", 40).await;
    let mut heard = String::new();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(6) {
        match tokio::time::timeout(Duration::from_secs(1), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => heard.push_str(&text),
            Ok(Some(Ok(_))) | Err(_) => {}
            Ok(Some(Err(e))) => panic!("stream: {e}"),
            Ok(None) => break,
        }
    }
    assert!(heard.contains(&theirs), "{heard}");
    assert!(!heard.contains("private-of-a"), "{heard}");
    assert!(!heard.contains(&mine), "{heard}");
}

/// 4.0.1 T08: the events of an account count its own line only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_events_count_the_callers_own_line() {
    let lab = lab().await;
    std::fs::create_dir_all(lab.h.workspace_root.join("b-ws")).unwrap();
    let cookie = r2c_other_login(&lab.h, "mallory").await;
    let wid = lab.h.register_workspace(&cookie, "b-ws").await;
    lab.create(HOLD, "req-p08-0001").await;
    let body =
        json!({"workspace_id": wid, "prompt": "HOLD b", "client_request_id": "req-p08-0002"});
    let (s, v) = lab.h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert_eq!(s, 202, "{v}");
    let theirs = v["id"].as_str().unwrap().to_string();
    let mine = lab.workspace("ws-c").await;
    let (s, v) = lab.try_create(&mine, ONE, "req-p08-0003").await;
    assert_eq!(s, 202, "{v}");
    let mine = v["id"].as_str().unwrap().to_string();
    let browser = Browser::connect(lab.h.port, &lab.cookie).await;
    assert_eq!(browser.sessions[&mine]["queue"]["position"], 1);
    let theirs_seen = Browser::connect(lab.h.port, &cookie).await;
    assert_eq!(theirs_seen.sessions[&theirs]["queue"]["position"], 1);
}
