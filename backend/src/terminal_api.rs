//! E05 Batch 5.2: the terminal of an attempt, read only. The output belongs to the owner of the
//! session while the workspace is theirs; a grant to read an execution does not give it. A viewer
//! reads what the Executor kept, from its own cursor: none of them touches the runtime, none can
//! send anything, and a slow one holds nobody back. Output is never written to a log.

use super::sessions_api::{self, ApiResult};
use super::{AppState, LoginWatch};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// Streams one account may hold open.
const VIEWERS: usize = 8;
const LOOK: Duration = Duration::from_millis(500);
/// A viewer that does not take a frame for this long is let go; it can come back with its cursor.
const SEND_LIMIT: Duration = Duration::from_secs(10);
/// Largest message a viewer may send, which is only ever a close or a ping.
const INCOMING: usize = 1024;

static OPEN: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);

/// A place among the streams of an account, given back when the stream ends.
struct Place(String);

impl Place {
    fn take(principal: &str) -> Option<Place> {
        let mut open = OPEN.lock().expect("viewer count");
        let n = open
            .get_or_insert_with(HashMap::new)
            .entry(principal.to_string())
            .or_default();
        (*n < VIEWERS).then(|| {
            *n += 1;
            Place(principal.to_string())
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = OPEN.lock().expect("viewer count");
        if let Some(open) = open.as_mut() {
            if let Some(n) = open.get_mut(&self.0) {
                *n -= 1;
                if *n == 0 {
                    open.remove(&self.0);
                }
            }
        }
    }
}

/// The records after `after`, with what is known about the rest. Ownership is asked every time.
async fn page(
    state: &AppState,
    principal: &str,
    sid: &str,
    attempt_id: &str,
    after: u64,
) -> Result<Value, ApiResult> {
    let journal = sessions_api::journal_of(state)?;
    sessions_api::load_owned_session(state, principal, sid).await?;
    let attempt = journal
        .get_attempt(attempt_id)
        .await
        .map_err(sessions_api::journal_failure)?
        .filter(|a| a.sid == sid)
        .ok_or_else(|| sessions_api::err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown attempt"))?;
    let ended = attempt.attempt_phase().is_ended();
    let mut v = json!({
        "session_id": sid,
        "attempt_id": attempt_id,
        "executor_instance_id": attempt.executor_instance_id,
        "available": false,
        "reason": Value::Null,
        "state": if ended { "incomplete" } else { "live" },
        "records": [],
        "first_seq": 0,
        "last_seq": 0,
        "next_after": after,
        "has_more": false,
        // The oldest output is gone.
        "truncated": false,
    });
    if attempt.executor_session_id.is_empty() {
        v["reason"] = json!("NOT_STARTED");
        return Ok(v);
    }
    let question = json!({
        "protocol_version": 1,
        "type": "TerminalRead",
        "session_id": attempt.executor_session_id,
        "payload": {"after": after},
    });
    let answer = match super::ipc_call(state, question).await {
        Ok(a) if a["ok"] == true => a,
        _ => {
            v["reason"] = json!("EXECUTOR_UNAVAILABLE");
            v["state"] = json!("unknown");
            return Ok(v);
        }
    };
    let live = answer["live"] == true;
    let gathered_by = answer["gathered_by"].as_str().unwrap_or("");
    let ours =
        attempt.executor_instance_id.is_empty() || gathered_by == attempt.executor_instance_id;
    if answer["found"] != true || !ours {
        if live && !ended {
            v["available"] = json!(true);
        } else {
            v["reason"] = json!("NOT_RETAINED");
            v["state"] = json!("incomplete");
        }
        return Ok(v);
    }
    v["available"] = json!(true);
    v["state"] = json!(match (live, answer["complete"] == true) {
        (true, _) => "live",
        (false, true) => "complete",
        (false, false) => "incomplete",
    });
    let next = answer["records"]
        .as_array()
        .and_then(|r| r.last())
        .and_then(|r| r["seq"].as_u64())
        .unwrap_or(after);
    v["next_after"] = json!(next);
    v["truncated"] = json!(answer["first_seq"].as_u64().unwrap_or(0) > 1);
    for key in ["records", "first_seq", "last_seq", "has_more"] {
        v[key] = answer[key].clone();
    }
    Ok(v)
}

fn cursor(params: &HashMap<String, String>) -> u64 {
    params
        .get("after")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((sid, attempt_id)): Path<(String, String)>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let principal = match sessions_api::authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    match page(&state, &principal, &sid, &attempt_id, cursor(&params)).await {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

pub async fn stream(
    ws: WebSocketUpgrade,
    mut headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    super::name_shown_account(&mut headers, &params);
    let (principal, via_cookie) = match super::authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return (e.0, Json(e.1)).into_response(),
    };
    if via_cookie && !super::origin_ok(&headers) {
        return sessions_api::err(
            StatusCode::FORBIDDEN,
            "CSRF_FAILED",
            "cross-origin websocket rejected",
        )
        .into_response();
    }
    let sid = params.get("session_id").cloned().unwrap_or_default();
    let attempt_id = params.get("attempt_id").cloned().unwrap_or_default();
    let after = cursor(&params);
    let mut watch = LoginWatch::new(headers, principal.clone());
    if !watch.stands(&state).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // Refused before the upgrade, as any other request.
    if let Err(e) = page(&state, &principal, &sid, &attempt_id, after).await {
        return e.into_response();
    }
    let Some(place) = Place::take(&principal) else {
        return sessions_api::err(
            StatusCode::TOO_MANY_REQUESTS,
            "TOO_MANY_VIEWERS",
            "too many terminal streams are open for this account",
        )
        .into_response();
    };
    ws.max_message_size(INCOMING)
        .max_frame_size(INCOMING)
        .on_upgrade(move |socket| async move {
            serve(socket, state, watch, sid, attempt_id, after).await;
            drop(place);
        })
}

async fn serve(
    mut socket: WebSocket,
    state: AppState,
    mut watch: LoginWatch,
    sid: String,
    attempt_id: String,
    mut after: u64,
) {
    let principal = watch.principal.clone();
    let mut told = Value::Null;
    // Whether the viewer may not read this any more, as opposed to a look that did not work.
    let mut withdrawn = false;
    'viewing: loop {
        if !watch.stands(&state).await {
            withdrawn = watch.refused;
            break;
        }
        // Refused, or not known whether the workspace is still theirs: nothing more is sent.
        let mut v = match page(&state, &principal, &sid, &attempt_id, after).await {
            Ok(v) => v,
            Err((status, _)) => {
                withdrawn = status.is_client_error();
                break;
            }
        };
        after = v["next_after"].as_u64().unwrap_or(after);
        let more = v["has_more"] == true;
        let done = !more && matches!(v["state"].as_str(), Some("complete" | "incomplete"));
        let now = json!([v["state"], v["available"], v["reason"]]);
        let news = v["records"].as_array().is_some_and(|r| !r.is_empty()) || now != told;
        if news {
            v["kind"] = json!("terminal");
            // The questions above take time: the login may have ended during them.
            if !watch.stands(&state).await {
                withdrawn = watch.refused;
                break;
            }
            let send = socket.send(Message::Text(v.to_string().into()));
            if !matches!(tokio::time::timeout(SEND_LIMIT, send).await, Ok(Ok(()))) {
                return;
            }
            told = now;
        }
        if done {
            break;
        }
        // A ping does not bring the next look closer.
        let pause = tokio::time::sleep(if more { Duration::ZERO } else { LOOK });
        tokio::pin!(pause);
        loop {
            tokio::select! {
                () = &mut pause => break,
                sent = socket.recv() => match sent {
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    // Nothing can be sent into a terminal.
                    _ => break 'viewing,
                },
            }
        }
    }
    // Said, so that the page takes it off the screen at once instead of finding out later.
    if withdrawn {
        let said = json!({"kind": "revoked"}).to_string();
        let _ = tokio::time::timeout(SEND_LIMIT, socket.send(Message::Text(said.into()))).await;
    }
    let _ = tokio::time::timeout(SEND_LIMIT, socket.send(Message::Close(None))).await;
}
