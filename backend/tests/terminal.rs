//! E05 Batch 5.2: the read-only terminal. What a shell tool of the runtime prints can be watched;
//! watching starts nothing, writes nothing and can send nothing in. And when a workspace changes
//! hands, the work of its former owner stops (residual S4).

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

use futures_util::{SinkExt, StreamExt};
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

/// Every text frame until the server closes the socket, or for `secs`.
async fn frames(ws: &mut Ws, secs: u64) -> (Vec<Value>, bool) {
    let mut all = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        match tokio::time::timeout_at(end, ws.next()).await {
            Err(_) => return (all, false),
            Ok(Some(Ok(Message::Text(t)))) => all.push(serde_json::from_str(t.as_ref()).unwrap()),
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return (all, true),
            Ok(Some(Ok(_))) => {}
        }
    }
}

async fn execution_of(lab: &Lab, sid: &str) -> (String, String) {
    until("a dispatched attempt", 30, || async {
        let v = lab.get(sid).await;
        let last = v["attempts"].as_array()?.last()?.clone();
        Some((
            last["attempt_id"].as_str()?.to_string(),
            last["executor_session_id"]
                .as_str()
                .filter(|s| !s.is_empty())?
                .to_string(),
        ))
    })
    .await
}

fn path(sid: &str, attempt: &str, after: u64) -> String {
    format!("/sessions/{sid}/attempts/{attempt}/terminal?after={after}")
}

fn live(sid: &str, attempt: &str, after: u64) -> String {
    format!("/ws/terminal?session_id={sid}&attempt_id={attempt}&after={after}&principal=owner")
}

async fn read(lab: &Lab, sid: &str, attempt: &str, after: u64) -> Value {
    let (s, v) = lab
        .h
        .call(&lab.cookie, "GET", &path(sid, attempt, after), None)
        .await;
    assert_eq!(s, 200, "{v}");
    v
}

fn records(v: &Value) -> Vec<Value> {
    v["records"].as_array().cloned().unwrap_or_default()
}

fn text(all: &[Value]) -> String {
    all.iter()
        .filter(|r| r["kind"] == "output")
        .filter_map(|r| r["text"].as_str())
        .collect()
}

fn of<'a>(all: &'a [Value], kind: &str) -> Vec<&'a Value> {
    all.iter().filter(|r| r["kind"] == kind).collect()
}

fn gaps(all: &[Value]) -> Vec<&str> {
    of(all, "gap")
        .iter()
        .filter_map(|r| r["reason"].as_str())
        .collect()
}

/// Read page by page until nothing more will come. Returns the records and the last answer.
async fn all_of(lab: &Lab, sid: &str, attempt: &str) -> (Vec<Value>, Value) {
    let t0 = Instant::now();
    let (mut after, mut all) = (0, Vec::new());
    loop {
        let v = read(lab, sid, attempt, after).await;
        all.extend(records(&v));
        after = v["next_after"].as_u64().unwrap();
        if v["state"] != "live" && v["has_more"] != true {
            return (all, v);
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "still live: {v}");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

fn seqs(all: &[Value]) -> Vec<u64> {
    all.iter().map(|r| r["seq"].as_u64().unwrap()).collect()
}

fn output_requests(lab: &Lab) -> usize {
    oc_log(&lab.h)
        .lines()
        .filter(|l| l.starts_with("output "))
        .count()
}

fn files_under(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(files_under(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

fn kept(lab: &Lab) -> String {
    files_under(&lab.h.spool_dir.join("terminal"))
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect()
}

fn server_logs(lab: &Lab) -> String {
    files_under(&lab.h.dir)
        .iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("server"))
        })
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect()
}

const STEPS: &str = "STEP-1\nSTEP-2\nSTEP-3\nSTEP-4\nSTEP-5\n";

/// T01, T02, T03, T04.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn watching_starts_nothing_and_shows_output_while_the_tool_runs() {
    let lab = lab().await;
    let sid = lab.create("SH:steps", "req-term-0001").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let spawns = lab.h.spawn_count();
    let early = until("the first line", 30, || async {
        let v = read(&lab, &sid, &attempt, 0).await;
        text(&records(&v)).contains("STEP-1").then_some(v)
    })
    .await;
    assert_eq!(early["state"], "live", "{early}");
    assert_eq!(early["available"], true, "{early}");
    assert!(
        !text(&records(&early)).contains("STEP-5"),
        "it came in pieces: {early}"
    );
    let (all, last) = all_of(&lab, &sid, &attempt).await;
    assert_eq!(text(&all), STEPS);
    assert_eq!(last["state"], "complete", "{last}");
    let begun = of(&all, "shell_start")[0];
    assert_eq!(begun["command"], "synthetic steps", "{begun}");
    assert!(begun["call_id"].as_str().unwrap().starts_with("call0_"));
    let ended = of(&all, "shell_end")[0];
    assert_eq!(
        (&ended["status"], &ended["exit"]),
        (&json!("exited"), &json!(0))
    );
    assert!(gaps(&all).is_empty(), "{all:?}");
    assert!(all.iter().all(|r| r["at_ms"].as_u64().unwrap() > 0));
    // No stdout/stderr is claimed: the runtime gives one stream.
    assert!(all.iter().all(|r| r.get("stream").is_none()));
    assert_eq!(lab.h.spawn_count(), spawns, "a viewer starts nothing");
    let made = oc_log(&lab.h);
    assert_eq!(made.lines().filter(|l| l.starts_with("create ")).count(), 1);
    // The runtime is asked for output only while a shell runs.
    let asked = output_requests(&lab);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(output_requests(&lab), asked);
    assert!(asked <= 20, "{asked} requests for five lines");
}

/// T05, T06: a page that comes back with its cursor gets what is new and nothing twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn coming_back_with_a_cursor_repeats_nothing() {
    let lab = lab().await;
    let sid = lab.create("SH:drip", "req-term-0002").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let first = until("some lines", 30, || async {
        let v = read(&lab, &sid, &attempt, 0).await;
        text(&records(&v)).contains("LINE-03").then_some(v)
    })
    .await;
    let after = first["next_after"].as_u64().unwrap();
    // The page is gone for a while, then reads on from where it was.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mut ws = open(lab.h.port, &lab.cookie, &live(&sid, &attempt, after))
        .await
        .unwrap();
    let (told, closed) = frames(&mut ws, 30).await;
    assert!(closed, "the stream ends when the output does");
    let rest: Vec<Value> = told.iter().flat_map(records).collect();
    assert!(seqs(&rest).iter().all(|s| *s > after), "{:?}", seqs(&rest));
    let mut joined = records(&first);
    joined.extend(rest);
    let mut sorted = seqs(&joined);
    sorted.dedup();
    assert_eq!(sorted, seqs(&joined), "in order, none twice");
    let want: String = (0..30).map(|i| format!("LINE-{i:02}\n")).collect();
    assert_eq!(text(&joined), want);
}

/// T07, T08, T09.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn viewers_see_the_same_and_a_slow_one_holds_nothing_back() {
    let lab = lab().await;
    let sid = lab.create("SH:steps", "req-term-0003").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let url = live(&sid, &attempt, 0);
    let mut one = open(lab.h.port, &lab.cookie, &url).await.unwrap();
    let mut two = open(lab.h.port, &lab.cookie, &url).await.unwrap();
    // Opened and never read.
    let _slow = open(lab.h.port, &lab.cookie, &url).await.unwrap();
    let (a, b) = tokio::join!(frames(&mut one, 40), frames(&mut two, 40));
    let a: Vec<Value> = a.0.iter().flat_map(records).collect();
    let b: Vec<Value> = b.0.iter().flat_map(records).collect();
    assert_eq!(a, b);
    assert_eq!(text(&a), STEPS);
    lab.completed(&sid).await;
    assert!(
        output_requests(&lab) <= 20,
        "one reader of the runtime for all viewers: {}",
        output_requests(&lab)
    );

    // Viewers are counted, and a closed one gives its place back.
    let sid = lab.create("SH:wait", "req-term-0004").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let url = live(&sid, &attempt, 0);
    let mut held = Vec::new();
    for _ in 0..40 {
        match open(lab.h.port, &lab.cookie, &url).await {
            Ok(ws) => held.push(ws),
            Err(e) => {
                assert!(e.contains("429"), "{e}");
                break;
            }
        }
    }
    assert!(held.len() >= 4 && held.len() <= 16, "{}", held.len());
    for mut ws in held.drain(..) {
        ws.close(None).await.ok();
    }
    until("the places are free again", 10, || async {
        open(lab.h.port, &lab.cookie, &url).await.ok().map(|_| ())
    })
    .await;
}

/// T10.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_attempt_has_its_own_output() {
    let lab = lab().await;
    let sid = lab.create("SH:fast", "req-term-0005").await;
    lab.completed(&sid).await;
    let (first, _) = execution_of(&lab, &sid).await;
    let (s, v) = lab.say(&sid, "SH:steps", "req-term-0006").await;
    assert!([200, 201, 202].contains(&s), "{v}");
    let second = until("the second attempt", 20, || async {
        let (a, _) = execution_of(&lab, &sid).await;
        (a != first).then_some(a)
    })
    .await;
    let (new, _) = all_of(&lab, &sid, &second).await;
    assert_eq!(text(&new), STEPS);
    let (old, last) = all_of(&lab, &sid, &first).await;
    assert_eq!(text(&old), "FAST-ONE\n");
    assert_eq!(last["attempt_id"], first.as_str());

    // The attempt of another session is not found under this one.
    let (s, v) = lab.try_create(&lab.wid, "SH:fast", "req-term-0007").await;
    assert!([201, 202].contains(&s), "{v}");
    let other = v["id"].as_str().unwrap().to_string();
    lab.completed(&other).await;
    let (s, v) = lab
        .h
        .call(&lab.cookie, "GET", &path(&other, &first, 0), None)
        .await;
    assert_eq!(s, 404, "{v}");
    assert!(open(lab.h.port, &lab.cookie, &live(&other, &first, 0))
        .await
        .is_err());
}

/// T11, T12, T13.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn others_are_refused_and_logout_and_takeover_cut_the_output() {
    let lab = lab().await;
    let sid = lab.create("SH:wait", "req-term-0008").await;
    let (attempt, exec) = execution_of(&lab, &sid).await;
    let eve = r2c_other_login(&lab.h, "eve").await;
    let url = path(&sid, &attempt, 0);
    let (s, v) = lab.h.call(&eve, "GET", &url, None).await;
    assert_eq!(s, 403, "{v}");
    let as_eve = live(&sid, &attempt, 0).replace("principal=owner", "principal=eve");
    assert!(open(lab.h.port, &eve, &as_eve).await.is_err());
    // A page that shows another account than the cookie is not served.
    assert!(open(lab.h.port, &eve, &live(&sid, &attempt, 0))
        .await
        .is_err());
    assert!(open(lab.h.port, "no-such-login", &live(&sid, &attempt, 0))
        .await
        .is_err());
    // Reading an execution by grant does not give its terminal: the output is the owner's.
    let grant = json!({"session_id": exec, "principal": "eve"});
    let (s, v) = lab
        .h
        .call(&lab.cookie, "POST", "/admin/grant", Some(&grant))
        .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(lab.h.call(&eve, "GET", &url, None).await.0, 403);

    // T12: signing out ends the stream.
    let second = lab.cookie.clone();
    let mut ws = open(lab.h.port, &second, &live(&sid, &attempt, 0))
        .await
        .unwrap();
    let (before, closed) = frames(&mut ws, 3).await;
    assert!(!before.is_empty() && !closed, "{before:?}");
    let host = format!("127.0.0.1:{}", lab.h.port);
    let headers = vec![
        ("cookie".to_string(), format!("ahq_session={second}")),
        ("x-ahq-csrf".to_string(), "1".to_string()),
        ("host".to_string(), host.clone()),
        ("origin".to_string(), format!("http://{host}")),
    ];
    let (s, ..) = raw(lab.h.port, "POST", "/auth/logout", None, &headers)
        .await
        .unwrap();
    assert_eq!(s, 200);
    let (after, closed) = frames(&mut ws, 8).await;
    assert!(closed, "{after:?}");
    // The viewer is told why, and nothing else follows.
    assert_eq!(after.last(), Some(&json!({"kind": "revoked"})), "{after:?}");

    // T13: the workspace is taken; nothing more is sent.
    let again = lab.h.login().await;
    let mut ws = open(lab.h.port, &again, &live(&sid, &attempt, 0))
        .await
        .unwrap();
    frames(&mut ws, 2).await;
    let taken = Instant::now();
    take(&lab, &lab.wid).await;
    let (after, closed) = frames(&mut ws, 8).await;
    assert!(closed);
    assert_eq!(after.last(), Some(&json!({"kind": "revoked"})), "{after:?}");
    println!(
        "MEASURE server stopped a terminal stream {} ms after the takeover",
        taken.elapsed().as_millis()
    );
    assert_eq!(lab.h.call(&again, "GET", &url, None).await.0, 403);
    assert!(open(lab.h.port, &again, &live(&sid, &attempt, 0))
        .await
        .is_err());
}

async fn take(lab: &Lab, wid: &str) {
    r2b_sql(
        &lab.h,
        &format!("UPDATE workspace SET owner_principal='nobody' WHERE meta::id(id)='{wid}';"),
    )
    .await;
}

/// T14: the Executor that gathered the output is gone. What it kept is told; no end is made up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_executor_restart_invents_nothing() {
    let mut lab = lab().await;
    let sid = lab.create("SH:wait", "req-term-0009").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let before = until("the line", 30, || async {
        let v = read(&lab, &sid, &attempt, 0).await;
        text(&records(&v))
            .contains("HOLDING")
            .then_some(records(&v))
    })
    .await;
    lab.kill_executor().await;
    let (s, v) = lab
        .h
        .call(&lab.cookie, "GET", &path(&sid, &attempt, 0), None)
        .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        (&v["available"], &v["reason"]),
        (&json!(false), &json!("EXECUTOR_UNAVAILABLE")),
        "{v}"
    );
    assert!(records(&v).is_empty(), "{v}");
    lab.h.spawn_executor().await;
    let v = until("the new Executor", 30, || async {
        let v = read(&lab, &sid, &attempt, 0).await;
        (v["available"] == true).then_some(v)
    })
    .await;
    assert_eq!(records(&v), before);
    assert_eq!(v["state"], "incomplete", "{v}");
    assert!(of(&before, "shell_end").is_empty() && of(&before, "end").is_empty());
}

/// T15, and a failed read of the output never fails the work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runtime_that_dies_or_cannot_be_read_is_told_as_it_was() {
    let lab = lab().await;
    let sid = lab.create("SH:unreadable", "req-term-0011").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    assert!(gaps(&all).contains(&"output_unreadable"), "{all:?}");

    // A shell whose events were never seen is shown from the final result of its tool.
    let sid = lab.create("SH:missed", "req-term-0012").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    assert_eq!(text(&all), "FAST-ONE\n");
    assert_eq!(of(&all, "output")[0]["source"], "final_result");

    // The exit status is the runtime's own.
    let sid = lab.create("SH:exit3", "req-term-0013").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    assert_eq!(of(&all, "shell_end")[0]["exit"], 3);

    // Last: a runtime that died may keep the only slot until somebody decides about it.
    let sid = lab.create("SH:die", "req-term-0010").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, last) = all_of(&lab, &sid, &attempt).await;
    assert_eq!(text(&all), "BEFORE-DEATH\n");
    assert_eq!(last["state"], "incomplete", "{last}");
    assert!(gaps(&all).contains(&"runtime_unavailable"), "{all:?}");
    assert!(
        of(&all, "shell_end").iter().all(|r| r["exit"].is_null()),
        "no exit status was seen: {all:?}"
    );
}

/// T16.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_stays_within_its_bounds() {
    let lab = lab_with(&[("AHQ_TERMINAL_MAX_BYTES", "524288")]).await;
    let sid = lab.create("SH:big", "req-term-0014").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let v = read(&lab, &sid, &attempt, 0).await;
    assert!(v.to_string().len() <= 200 * 1024, "{}", v.to_string().len());
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    assert!(text(&all).ends_with("END\n"), "the end is kept");
    assert!(
        gaps(&all).contains(&"output_too_large") || v["truncated"] == true,
        "what is missing is said: {v}"
    );
    let size: u64 = files_under(&lab.h.spool_dir.join("terminal"))
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().len())
        .sum();
    assert!(size <= 524_288 + 96 * 1024, "{size}");
    // Not the whole of three megabytes was fetched.
    let fetched: u64 = oc_log(&lab.h)
        .lines()
        .filter_map(|l| l.strip_prefix("output "))
        .map(|l| {
            let mut n = l.split(' ').skip(1).map(|v| v.parse::<u64>().unwrap());
            let (a, b) = (n.next().unwrap(), n.next().unwrap());
            b - a
        })
        .sum();
    assert!(fetched <= 2 * 1024 * 1024, "{fetched}");
}

/// T17.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn characters_cut_in_two_arrive_whole() {
    let lab = lab().await;
    let sid = lab.create("SH:uni", "req-term-0015").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    assert_eq!(text(&all), "A\u{e9}\u{6f22} \u{1f600}\n");
}

/// T18, T19.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dangerous_sequences_and_known_credentials_are_not_passed_on() {
    let lab = lab().await;
    let sid = lab.create("SH:evil SH:bin", "req-term-0016").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, _) = all_of(&lab, &sid, &attempt).await;
    let t = text(&all);
    assert!(
        t.starts_with("abcdef\u{1b}[31mred\u{1b}[0mghi\nbefore\n"),
        "{t:?}"
    );
    assert!(t.ends_with("after\n"), "{t:?}");
    assert!(gaps(&all).contains(&"binary_output"), "{all:?}");
    assert!(!kept(&lab).contains("U1lOVEg"), "not kept either");

    let sid = lab.create("SH:secret SH:secretcmd", "req-term-0017").await;
    lab.completed(&sid).await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let (all, last) = all_of(&lab, &sid, &attempt).await;
    let t = text(&all);
    assert!(t.contains("plain words stay"), "{t}");
    let everything = format!(
        "{}{}{last}{}{}",
        serde_json::to_string(&all).unwrap(),
        kept(&lab),
        std::fs::read_to_string(lab.h.dir.join("executor.log")).unwrap_or_default(),
        server_logs(&lab),
    );
    for part in [
        "SYNTHAAAA",
        "BBBB0123",
        "SYNTHCCCC",
        "SYNTHDDDD",
        "SYNTHEEEE",
        "SYNTHFFFF",
        "SYNTHCMD",
        "fakepw",
    ] {
        assert!(!everything.contains(part), "{part} leaked");
    }
}

/// T20.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_can_be_sent_into_a_terminal() {
    let lab = lab().await;
    let sid = lab.create("SH:wait", "req-term-0018").await;
    let (attempt, _) = execution_of(&lab, &sid).await;
    let url = format!("/sessions/{sid}/attempts/{attempt}/terminal");
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let body = json!({"data": "ls\n"});
        let (s, v) = lab.h.call(&lab.cookie, method, &url, Some(&body)).await;
        assert_eq!(s, 405, "{method}: {v}");
    }
    // The instruction reaches the runtime a moment after the session was made.
    let prompts_before = until("the instruction at the runtime", 30, || async {
        let n = prompts(&lab.h);
        (n > 0).then_some(n)
    })
    .await;
    for sent in [
        Message::Text("ls\n".into()),
        Message::Binary(b"ls\n".to_vec().into()),
    ] {
        let mut ws = open(lab.h.port, &lab.cookie, &live(&sid, &attempt, 0))
            .await
            .unwrap();
        ws.send(sent).await.unwrap();
        let (_, closed) = frames(&mut ws, 8).await;
        assert!(closed, "a viewer that sends is closed");
    }
    assert_eq!(prompts(&lab.h), prompts_before);
    let (s, v) = lab
        .h
        .call(&lab.cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!((s, v["status"].as_str()), (200, Some("running")), "{v}");
}

async fn attempt_row(lab: &Lab, sid: &str, field: &str) -> Vec<String> {
    let q = format!("SELECT VALUE {field} FROM execution_attempt WHERE sid='{sid}';");
    ask_db(&lab.h, &q).await.take(0).unwrap()
}

async fn audit_of(lab: &Lab, sid: &str) -> Vec<String> {
    let q = format!(
        "SELECT VALUE action + ' ' + outcome_json FROM recovery_audit WHERE hq_session_id='{sid}';"
    );
    ask_db(&lab.h, &q).await.take(0).unwrap()
}

/// T21: what waits in the queue of a taken workspace is cancelled and never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_cancels_what_waits_in_the_queue() {
    let lab = lab().await;
    let other = lab.workspace("b-ws").await;
    let running = lab.create(HOLD, "req-term-0019").await;
    lab.running(&running).await;
    let waiting = waits(
        &lab.try_create(&other, ONE, "req-term-0020").await,
        &["EXECUTION_SLOT_EXHAUSTED"],
    );
    let spawns = lab.h.spawn_count();
    take(&lab, &other).await;
    until("the entry is cancelled", 20, || async {
        (attempt_row(&lab, &waiting, "phase").await == ["CANCELLED"]).then_some(())
    })
    .await;
    let q = format!("SELECT VALUE cancelled_by FROM work_queue WHERE hq_session_id='{waiting}';");
    let by: Vec<String> = ask_db(&lab.h, &q).await.take(0).unwrap();
    assert_eq!(by, ["system:workspace_transfer"]);
    let audit = until("an audit line", 10, || async {
        let a = audit_of(&lab, &waiting).await;
        (!a.is_empty()).then_some(a)
    })
    .await;
    assert!(
        audit[0].starts_with("WORKSPACE_TRANSFER_STOP "),
        "{audit:?}"
    );
    assert_eq!(lab.h.spawn_count(), spawns, "never sent");
    assert_eq!(attempt_row(&lab, &running, "phase").await, ["RUNNING"]);
}

/// T22: work that runs or asks for a permission is stopped through the Executor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_stops_work_that_runs_or_asks() {
    for prompt in [HOLD, ASK] {
        let lab = lab().await;
        let sid = lab.create(prompt, "req-term-0021").await;
        let (attempt, exec) = execution_of(&lab, &sid).await;
        lab.see(&sid, "up", |l| {
            l["runtime_state"] == "running" || l["runtime_state"] == "waiting_permission"
        })
        .await;
        let runtime = lab.pid("e03-ws", "fake-server.pid").await;
        let eve = r2c_other_login(&lab.h, "eve").await;
        r2b_sql(
            &lab.h,
            &format!(
                "UPDATE workspace SET owner_principal='eve' WHERE meta::id(id)='{}';",
                lab.wid
            ),
        )
        .await;
        until("the attempt is cancelled", 30, || async {
            (attempt_row(&lab, &sid, "phase").await == ["CANCELLED"]).then_some(())
        })
        .await;
        gone(runtime).await;
        assert!(!lab.claimed(&sid).await, "released once proven stopped");
        let audit = until("the audit of the result", 10, || async {
            let a = audit_of(&lab, &sid).await;
            a.iter().any(|l| l.contains("CANCELLED")).then_some(a)
        })
        .await;
        assert!(
            audit
                .iter()
                .any(|l| l.contains(&exec) && l.contains(&attempt)),
            "{audit:?}"
        );
        // Neither the new owner nor the old one gets the session.
        for who in [&eve, &lab.cookie] {
            let (s, v) = lab
                .h
                .call(who, "GET", &format!("/sessions/{sid}"), None)
                .await;
            assert_eq!(s, 403, "{v}");
        }
        // Stopping once is one command.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let q = format!(
            "SELECT VALUE command_type FROM command_intent WHERE hq_session_id='{sid}' AND command_type='session.stop';"
        );
        let stops: Vec<String> = ask_db(&lab.h, &q).await.take(0).unwrap();
        assert_eq!(stops.len(), 1, "{stops:?}");
    }
}

/// A stop that cannot be proven keeps the claim; a database that cannot be read cancels nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_never_releases_what_is_not_proven_stopped() {
    let mut lab = lab().await;
    let sid = lab.create(HOLD, "req-term-0022").await;
    lab.running(&sid).await;

    let db = lab.h.surreal.as_ref().unwrap().id().unwrap() as i32;
    assert_eq!(unsafe { libc::kill(db, libc::SIGSTOP) }, 0);
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(unsafe { libc::kill(db, libc::SIGCONT) }, 0);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(attempt_row(&lab, &sid, "phase").await, ["RUNNING"]);

    // The Executor is replaced: the new one cannot prove whose the processes are.
    lab.kill_executor().await;
    lab.h.spawn_executor().await;
    take(&lab, &lab.wid).await;
    until("a stop was asked for", 30, || async {
        (!audit_of(&lab, &sid).await.is_empty()).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_ne!(attempt_row(&lab, &sid, "phase").await, ["CANCELLED"]);
    assert!(lab.claimed(&sid).await, "the claim is kept");
}

/// Review B2: a stop that could not reach the Executor is asked for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_stop_that_was_never_sent_is_tried_again() {
    let lab = lab().await;
    let sid = lab.create(HOLD, "req-term-0023").await;
    lab.running(&sid).await;
    let socket = lab.h.ipc_dir.join("executor.sock");
    let away = lab.h.ipc_dir.join("away.sock");
    std::fs::rename(&socket, &away).unwrap();
    take(&lab, &lab.wid).await;
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert_eq!(attempt_row(&lab, &sid, "phase").await, ["RUNNING"]);
    assert!(lab.claimed(&sid).await);
    std::fs::rename(&away, &socket).unwrap();
    until("the attempt is cancelled", 30, || async {
        (attempt_row(&lab, &sid, "phase").await == ["CANCELLED"]).then_some(())
    })
    .await;
    let q = format!(
        "SELECT VALUE state FROM command_intent WHERE hq_session_id='{sid}' AND command_type='session.stop';"
    );
    let stops: Vec<String> = ask_db(&lab.h, &q).await.take(0).unwrap();
    assert!(
        stops.len() <= 3,
        "not a new command for every look: {stops:?}"
    );
    let audit = audit_of(&lab, &sid).await;
    assert!(audit.iter().any(|l| l.contains("CANCELLED")), "{audit:?}");
}
