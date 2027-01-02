//! E05 Batch 5.4: what a tool or a shell printed reaches a browser only cleaned, on every route
//! that carries it. All credentials here are made up; each contains `SYNTH`.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(port: u16, cookie: &str, path: &str) -> Ws {
    let mut request = format!("ws://127.0.0.1:{port}{path}")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("cookie", format!("ahq_session={cookie}").parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// Every text frame until `done` says so, the server closes, or `secs` pass.
async fn frames(ws: &mut Ws, secs: u64, done: impl Fn(&str) -> bool) -> Vec<String> {
    let mut all = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(secs);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(end, ws.next()).await {
        if let Message::Text(t) = message {
            let last = done(t.as_ref());
            all.push(t.to_string());
            if last {
                break;
            }
        }
    }
    all
}

/// Nothing of a credential, and nothing that would drive a terminal.
#[track_caller]
fn clean(what: &str, text: &str) {
    for bad in [
        "SYNTH", "U1lOVEg", "\u{1b}", "\\u001b", "]52;", "\\u009b", "\u{202e}",
    ] {
        if let Some(at) = text.find(bad) {
            let from = text[..at].char_indices().rev().nth(60).map_or(0, |c| c.0);
            let near: String = text[from..].chars().take(160).collect();
            panic!("{what} carries {bad:?}: …{near}…");
        }
    }
}

/// What the conversation of an attempt reads as: the pieces of its text joined.
fn spoken(transcript: &str) -> String {
    transcript
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["type"] == "session.text.delta")
        .filter_map(|e| e["data"]["delta"].as_str().map(String::from))
        .collect()
}

/// The same from the frames of the execution stream.
fn streamed(frames: &[String]) -> String {
    let mut all = String::new();
    for frame in frames {
        let v: Value = serde_json::from_str(frame).unwrap();
        if v["kind"] == "snapshot" {
            all = v["output_tail"].as_str().unwrap_or("").to_string();
        }
        if v["kind"] != "event" {
            continue;
        }
        all.push_str(v["before"].as_str().unwrap_or(""));
        let inner = &v["event"]["payload"]["event"];
        if inner.is_object() {
            all.push_str(&format!("{inner}\n"));
        }
    }
    all
}

async fn execution_of(lab: &Lab, sid: &str) -> String {
    until("a dispatched attempt", 30, || async {
        let v = lab.get(sid).await;
        v["attempts"].as_array()?.last()?["executor_session_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
    })
    .await
}

fn live(execution: &str) -> String {
    format!("/ws?session_id={execution}&principal=owner")
}

const LEAKS: &str = "SH:secret SH:evil SH:secretcmd CHATLEAK";

#[track_caller]
fn conversation_is_whole(text: &str) {
    for kept in [
        "The key is ",
        " ok.",
        "Token: disimpan aman, basic understanding.",
        "export API_TOKEN=",
        "end",
    ] {
        assert!(text.contains(kept), "{kept:?} is gone: {text:?}");
    }
    assert!(text.contains("\u{2039}disensor\u{203a}"), "{text:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_execution_stream_and_the_session_carry_no_raw_output() {
    let lab = lab().await;
    let sid = lab.create(LEAKS, "req-egress-0001").await;
    let execution = execution_of(&lab, &sid).await;
    let mut first = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let heard = tokio::spawn(async move {
        frames(&mut first, 60, |t| {
            t.contains("session.execution.succeeded")
        })
        .await
    });
    // One that joins in the middle gets the past from the snapshot and the rest as it comes.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let mut late = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let joined = frames(&mut late, 60, |t| t.contains("session.execution.succeeded")).await;
    let heard = heard.await.unwrap();
    let done = lab.completed(&sid).await;

    for (what, all) in [("the stream", &heard), ("a late stream", &joined)] {
        clean(what, &all.concat());
        // The text cut between pieces is rebuilt as the browser would, and holds nothing.
        let text = spoken(&streamed(all));
        clean(what, &text);
        conversation_is_whole(&text);
        let transcript = streamed(all);
        for kept in [
            "plain words stay",
            "session.tool.success",
            "session.tool.failed",
            "curl -H",
            "bash",
        ] {
            assert!(transcript.contains(kept), "{what}: {kept:?} is gone");
        }
    }

    // A browser that comes after the end.
    let mut after = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let snapshot = frames(&mut after, 3, |t| t.contains("\"snapshot\""))
        .await
        .concat();
    assert!(snapshot.contains("plain words stay"), "{snapshot}");
    clean("the snapshot after the end", &snapshot);

    let output = done["attempts"][0]["output"].as_str().unwrap().to_string();
    clean("the session detail", &done.to_string());
    let text = spoken(&output);
    clean("the stored transcript", &text);
    conversation_is_whole(&text);
    for kept in ["plain words stay", "curl -H", "deploy --password", "boom "] {
        assert!(output.contains(kept), "{kept:?} is gone: {output}");
    }

    // What is stored was not touched: it is cleaned when it is read, so old records are too.
    let stored = r2a_journal(&lab.h).await.list_attempts(&sid).await.unwrap();
    assert!(stored[0].output.contains("SYNTHERR0123"));

    for path in [
        "/sessions".to_string(),
        format!("/sessions/{sid}/continuity"),
        format!("/sessions/{sid}/commands"),
        "/attention".to_string(),
    ] {
        let (s, v) = lab.h.call(&lab.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{path} {v}");
        clean(&path, &v.to_string());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permission_request_shows_what_is_asked_without_the_credential() {
    let lab = lab().await;
    let mut workspace = open(lab.h.port, &lab.cookie, "/ws/workspace?principal=owner").await;
    let sid = lab
        .create(
            "ASKLEAK ASK Create ASKED.txt containing exactly ASKED_OK.",
            "req-egress-0002",
        )
        .await;
    let asked = until("the request", 30, || async {
        let v = lab.get(&sid).await;
        v["pending_permissions"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
            .then_some(v)
    })
    .await;
    clean("the session detail", &asked.to_string());
    let shown = asked["pending_permissions"][0]["resources"].to_string();
    assert!(
        shown.contains("ASKED.txt") && shown.contains("curl --token"),
        "{shown}"
    );
    let (_, list) = lab.h.call(&lab.cookie, "GET", "/attention", None).await;
    clean("/attention", &list.to_string());
    let item = list["items"][0]["id"].as_str().unwrap_or("").to_string();
    assert!(!item.is_empty(), "{list}");
    let (s, one) = lab
        .h
        .call(&lab.cookie, "GET", &format!("/attention/{item}"), None)
        .await;
    assert_eq!(s, 200);
    clean("an attention item", &one.to_string());
    assert!(one.to_string().contains("curl --token"), "{one}");
    let pushed = frames(&mut workspace, 3, |_| false).await.concat();
    assert!(pushed.contains(&sid), "{pushed}");
    clean("the workspace stream", &pushed);
}

/// The routes of E02 pass on what the Executor says about a process of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_execution_routes_carry_no_raw_output() {
    // The echo of the line discipline writes a control character as `^[`: printed text, which
    // drives nothing. What the process itself printed carries neither.
    let typed = |text: String| text.replace("^[]52;c;U1lOVEg=^G", "");
    let lab = lab().await;
    let body = json!({"idempotency_key": "egress-echo-0001", "fixture_mode": "echo"});
    let (s, made) = lab
        .h
        .call(&lab.cookie, "POST", "/executions", Some(&body))
        .await;
    assert_eq!(s, 201, "{made}");
    clean("POST /executions", &made.to_string());
    let execution = made["session_id"].as_str().unwrap().to_string();
    let mut ws = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let first = frames(&mut ws, 2, |_| false).await;
    for (n, data) in [
        "password=SYNTHIN0123456789\n",
        "ghp_SYNTHIN0123456789abcdefghij \u{1b}]52;c;U1lOVEg=\u{7}shown\n",
    ]
    .iter()
    .enumerate()
    {
        let body = json!({"data": data, "idempotency_key": format!("egress-in-{n:04}")});
        let path = format!("/executions/{execution}/input");
        let (s, v) = lab.h.call(&lab.cookie, "POST", &path, Some(&body)).await;
        assert_eq!(s, 200, "{v}");
        clean("the answer to input", &typed(v.to_string()));
    }
    let mut all = first;
    all.extend(frames(&mut ws, 3, |_| false).await);
    clean("the stream of the process", &typed(all.concat()));
    assert!(all.concat().contains("shown"), "{all:?}");
    for path in [
        format!("/executions/{execution}"),
        "/executions/by-command/egress-echo-0001".to_string(),
    ] {
        let (s, v) = lab.h.call(&lab.cookie, "GET", &path, None).await;
        assert_eq!(s, 200, "{path} {v}");
        clean(&path, &typed(v.to_string()));
        assert!(v["output_tail"].as_str().unwrap().contains("shown"), "{v}");
    }
    let mut again = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let snapshot = frames(&mut again, 3, |t| t.contains("\"snapshot\""))
        .await
        .concat();
    clean("the snapshot of the process", &typed(snapshot));
    let (_, v) = lab
        .h
        .call(
            &lab.cookie,
            "POST",
            &format!("/executions/{execution}/cancel"),
            Some(&json!({})),
        )
        .await;
    clean("the answer to cancel", &typed(v.to_string()));
}

/// Review B1: the words of a provider about a failure, and of the runtime about a refused answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn errors_in_the_words_of_the_runtime_are_cleaned() {
    let lab = lab().await;
    let failed = lab
        .create(
            "PFAIL:auth PMSG=sk-synth0123456789abcdef",
            "req-egress-0003",
        )
        .await;
    let done = lab.h.wait_session(&lab.cookie, &failed, "failed", 40).await;
    let (s, continuity) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!("/sessions/{failed}/continuity"),
            None,
        )
        .await;
    assert_eq!(s, 200, "{continuity}");
    assert!(
        continuity.to_string().contains("synthetic"),
        "the reason is shown: {continuity}"
    );
    for (what, v) in [("continuity", &continuity), ("the session", &done)] {
        assert!(
            !v.to_string().contains("synthetic sk-synth"),
            "{what} carries the key: {v}"
        );
    }
    let (_, list) = lab.h.call(&lab.cookie, "GET", "/attention", None).await;
    assert!(!list.to_string().contains("synthetic sk-synth"), "{list}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_reply_does_not_quote_the_runtime() {
    let lab = lab().await;
    let sid = lab
        .create(
            "BADREPLY ASK Create ASKED.txt containing exactly ASKED_OK.",
            "req-egress-0004",
        )
        .await;
    let asked = until("the request", 30, || async {
        let v = lab.get(&sid).await;
        v["pending_permissions"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
            .then_some(v)
    })
    .await;
    let p = &asked["pending_permissions"][0];
    let body = json!({"decision": "once", "attempt_id": p["attempt_id"]});
    let path = format!("permissions/{}/reply", p["id"].as_str().unwrap());
    let (s, v) = lab.post(&sid, &path, body).await;
    assert!(s >= 400, "{s} {v}");
    clean("the answer to a refused reply", &v.to_string());
    let (_, after) = lab
        .h
        .call(
            &lab.cookie,
            "GET",
            &format!("/sessions/{sid}/commands"),
            None,
        )
        .await;
    clean("the commands after it", &after.to_string());
}

/// Review M2: a snapshot is there also when the tools printed more than one answer can carry.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_survives_much_tool_output() {
    let lab = lab().await;
    let sid = lab.create("BULK HOLD", "req-egress-0005").await;
    let execution = execution_of(&lab, &sid).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let mut ws = open(lab.h.port, &lab.cookie, &live(&execution)).await;
    let snapshot = frames(&mut ws, 20, |t| t.contains("\"snapshot\""))
        .await
        .concat();
    assert!(
        snapshot.contains("bk39"),
        "{}",
        &snapshot[..snapshot.len().min(600)]
    );
    assert!(snapshot.contains("bulk ends."), "the end is there");
}
