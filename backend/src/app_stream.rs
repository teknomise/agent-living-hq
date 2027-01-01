//! One shared state for every mode of the application (E05.02). Included from `agent-hq-server.rs`.
//!
//! A session is described once, here, in a summary that carries no transcript. The list
//! (`GET /sessions`) and the stream (`GET /ws/workspace`) are made of the same summaries and the
//! same counts, so Office, Communication, Multi-Agent and the HUD cannot say different things.
//!
//! The stream: a `snapshot`, then `delta`s with a number that goes up by one. A browser that
//! sees a number missing reconnects and gets a new snapshot; nothing is replayed. One task
//! publishes, so a snapshot and the deltas after it cannot overlap.

use super::attention_api;
use super::queue_api::{own_position, queue_view, writer_view};
use super::sessions_api::{
    activity_of, attempt_resources, journal_of, lifecycle_of, session_summary, ApiResult,
};
use super::{is_revoked, AppState, LoginWatch};
use agent_hq_backend::attention::{is_active, Attention};
use agent_hq_backend::session_store::{AgentSessionOut, AttemptOut};
use axum::{
    extract::ws::{Message, WebSocket},
    http::HeaderMap,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::{mpsc, Notify};

/// Ended sessions a browser is sent without asking; older ones are fetched page by page.
pub(super) const WINDOW: usize = 50;
/// Changes that arrive together are told together.
const COALESCE: Duration = Duration::from_millis(15);
/// Between two looks that nothing asked for: what only the clock changes (freshness, a silent
/// Executor) shows within this.
const LOOK: Duration = Duration::from_secs(2);
const PING: Duration = Duration::from_secs(5);
/// Frames a slow browser may be behind before it is let go (it reconnects and starts anew).
const BACKLOG: usize = 64;

static CHANGED: Notify = Notify::const_new();

/// Something a browser may be showing was written.
pub(super) fn changed() {
    CHANGED.notify_one();
}

/// Statuses that are not the end of anything.
const OPEN: [&str; 5] = [
    "queued",
    "starting",
    "running",
    "unknown",
    "cancel_unverified",
];

/// What is counted over ALL sessions of the caller, whatever is shown.
fn counts(sessions: &[AgentSessionOut], active: &[&Attention]) -> Value {
    let status = |wanted: &[&str]| {
        sessions
            .iter()
            .filter(|s| wanted.contains(&s.status.as_str()))
            .count()
    };
    let asking: HashSet<&str> = active.iter().map(|i| i.hq_session_id.as_str()).collect();
    json!({
        "total": sessions.len(),
        "working": status(&["starting", "running"]),
        "queued": status(&["queued"]),
        "disturbed": status(&["unknown", "cancel_unverified"]),
        "needs_you": active.len(),
        "needs_you_sessions": asking.len(),
    })
}

fn clip(text: &str) -> String {
    text.chars().take(160).collect()
}

/// Which sessions to describe.
pub(super) enum Which<'a> {
    All,
    /// Everything open or asking, the newest `WINDOW`, and these.
    Window(&'a HashSet<String>),
    /// At most `limit`, older than the cursor `created_ms:sid`.
    Page {
        limit: usize,
        before: Option<(i64, String)>,
    },
}

pub(super) struct Projection {
    /// Newest first.
    pub sessions: Vec<Value>,
    pub counts: Value,
    pub attention: Value,
    /// Every session the account may see, listed here or not.
    pub held: HashSet<String>,
    /// Where the next page starts; null = there is nothing older.
    pub next: Value,
}

/// Read what the summaries are made of in a handful of queries, however many sessions there are.
pub(super) async fn project(
    state: &AppState,
    principal: &str,
    which: Which<'_>,
) -> Result<Projection, ApiResult> {
    let journal = journal_of(state)?;
    let failed = super::sessions_api::journal_failure;
    let all = journal
        .list_held_sessions(principal)
        .await
        .map_err(failed)?;
    let items = journal.attention_held_by(principal).await.map_err(failed)?;
    let active: Vec<&Attention> = items.iter().filter(|i| is_active(&i.state)).collect();

    let mut next = Value::Null;
    let chosen: Vec<&AgentSessionOut> = match which {
        Which::All => all.iter().collect(),
        Which::Window(also) => {
            let asking: HashSet<&str> = active.iter().map(|i| i.hq_session_id.as_str()).collect();
            if let Some(s) = all.get(WINDOW.saturating_sub(1)) {
                if all.len() > WINDOW {
                    next = json!(format!("{}:{}", s.created_ms, s.sid));
                }
            }
            all.iter()
                .enumerate()
                .filter(|(i, s)| {
                    *i < WINDOW
                        || OPEN.contains(&s.status.as_str())
                        || asking.contains(s.sid.as_str())
                        || also.contains(&s.sid)
                })
                .map(|(_, s)| s)
                .collect()
        }
        Which::Page { limit, before } => {
            // The list is ordered by (created_ms, sid), newest first.
            let older: Vec<&AgentSessionOut> = all
                .iter()
                .filter(|s| {
                    before
                        .as_ref()
                        .is_none_or(|(ms, sid)| (s.created_ms, &s.sid) < (*ms, sid))
                })
                .collect();
            let page: Vec<&AgentSessionOut> = older.iter().take(limit).copied().collect();
            if older.len() > page.len() {
                if let Some(s) = page.last() {
                    next = json!(format!("{}:{}", s.created_ms, s.sid));
                }
            }
            page
        }
    };

    // E05 batch 2.1: the number of each session in the order the account made them, from the whole
    // list (newest first), so that a page or a window numbers them the same.
    let ordinals: HashMap<&str, usize> = all
        .iter()
        .enumerate()
        .map(|(i, s)| (s.sid.as_str(), all.len() - i))
        .collect();
    let sids: Vec<String> = chosen.iter().map(|s| s.sid.clone()).collect();
    let attempts = journal.attempts_light(&sids).await.map_err(failed)?;
    let waiting = journal.waiting().await.map_err(failed)?;
    let writers = journal.held_writers().await.map_err(failed)?;
    let limits = journal.limits().await.map_err(failed)?;
    let mut latest: HashMap<&str, &AttemptOut> = HashMap::new();
    for a in &attempts {
        let kept = latest.entry(a.sid.as_str()).or_insert(a);
        if a.attempt_no > kept.attempt_no {
            *kept = a;
        }
    }
    let now = agent_hq_backend::events::now_ms() as i64;

    let sessions = chosen
        .iter()
        .map(|s| {
            let mut v = session_summary(s);
            v["ordinal"] = json!(ordinals[s.sid.as_str()]);
            let last = latest.get(s.sid.as_str()).copied();
            let context: Value = serde_json::from_str(&s.work_context_json).unwrap_or(Value::Null);
            v["objective"] = context["objective"]
                .as_str()
                .map_or(Value::Null, |o| json!(clip(o)));
            // One session has at most one instruction that waits.
            let place = waiting.iter().find(|e| e.hq_session_id == s.sid);
            v["queue"] = place.map_or(Value::Null, |e| {
                queue_view(e, Some(own_position(&waiting, e)))
            });
            v["attempt_count"] = json!(last.map_or(0, |a| a.attempt_no));
            v["latest_phase"] = last.map_or(Value::Null, |a| json!(a.phase));
            v["attempt"] = last.map_or(Value::Null, |a| {
                json!({
                    "attempt_id": a.attempt_id,
                    "attempt_no": a.attempt_no,
                    "phase": a.phase,
                    "terminal": a.attempt_phase().is_ended(),
                    "executor_session_id":
                        (!a.executor_session_id.is_empty()).then_some(&a.executor_session_id),
                    "started_ms": a.started_ms,
                    "prompt": a.prompt,
                })
            });
            let blocked = last.is_some_and(|a| !a.attempt_phase().is_ended());
            let context = json!({
                "identity": {"new_execution_blocked": blocked},
                "freshness": v["freshness"],
            });
            v["lifecycle"] = last.map_or(Value::Null, |a| {
                lifecycle_of(state, s, std::slice::from_ref(a), &context)
            });
            v["activity"] = activity_of(last, &v["lifecycle"]);
            v["workspace_reservation"] = last
                .and_then(|a| writers.iter().find(|w| w.attempt_id == a.attempt_id))
                .map_or(Value::Null, writer_view);
            v["reservation"] = last.map_or(Value::Null, |a| {
                attempt_resources(a)["reservation"]["state"].clone()
            });
            // Only what the runtime reported about the model this session is known to use. Where
            // it is not known which key the folder uses, only what its own owner ran into.
            let used = super::sessions_api::known_sources(&s.workspace_id);
            v["provider"] = limits
                .iter()
                .filter(|l| !s.model.is_empty() && l.applies(&s.model, &[]))
                .filter(|l| match &used {
                    Some(all) => {
                        l.covers(Some(&all.get(l.provider()).cloned().unwrap_or_default()))
                    }
                    None => l.principal == principal,
                })
                .max_by_key(|l| (l.holds(now), l.observed_ms))
                .map_or(
                    Value::Null,
                    |l| json!({"status": l.status, "holds": l.holds(now)}),
                );
            let asking: Vec<&&Attention> =
                active.iter().filter(|i| i.hq_session_id == s.sid).collect();
            v["attention"] = asking
                .iter()
                .map(|i| json!({"id": i.attention_id, "kind": i.kind, "state": i.state}))
                .collect();
            let disturbed = ["unknown", "cancel_unverified"].contains(&s.status.as_str())
                || v["lifecycle"]["failure"]["since_ms"].is_number();
            v["recovery"] = json!(if disturbed { "needs_check" } else { "none" });
            v
        })
        .collect();

    Ok(Projection {
        sessions,
        counts: counts(&all, &active),
        attention: attention_api::listing(&items),
        held: all.iter().map(|s| s.sid.clone()).collect(),
        next,
    })
}

struct Join {
    principal: String,
    frames: mpsc::Sender<String>,
}

struct Browser {
    frames: mpsc::Sender<String>,
    seq: u64,
}

/// What the browsers of one account were told last.
#[derive(Default)]
struct Told {
    browsers: Vec<Browser>,
    sessions: HashMap<String, String>,
    ids: HashSet<String>,
    held: HashSet<String>,
    counts: Value,
    attention: Value,
    executor: Value,
}

static JOINS: OnceLock<mpsc::UnboundedSender<Join>> = OnceLock::new();

pub(super) fn spawn_publisher(state: AppState) {
    let (tx, mut joins) = mpsc::unbounded_channel::<Join>();
    if JOINS.set(tx).is_err() {
        return;
    }
    tokio::spawn(async move {
        let mut accounts: HashMap<String, Told> = HashMap::new();
        loop {
            let mut newcomers = Vec::new();
            tokio::select! {
                join = joins.recv() => match join {
                    Some(join) => newcomers.push(join),
                    None => return,
                },
                () = CHANGED.notified() => tokio::time::sleep(COALESCE).await,
                () = tokio::time::sleep(LOOK), if !accounts.is_empty() => {}
            }
            while let Ok(join) = joins.try_recv() {
                newcomers.push(join);
            }
            for told in accounts.values_mut() {
                told.browsers.retain(|b| !b.frames.is_closed());
            }
            for join in &newcomers {
                accounts.entry(join.principal.clone()).or_default();
            }
            accounts.retain(|principal, t| {
                !t.browsers.is_empty() || newcomers.iter().any(|j| j.principal == *principal)
            });
            for (principal, told) in accounts.iter_mut() {
                if is_revoked(&state, principal) {
                    for b in told.browsers.drain(..) {
                        let _ = b.frames.try_send(json!({"kind": "revoked"}).to_string());
                    }
                    continue;
                }
                let mine: Vec<&Join> = newcomers
                    .iter()
                    .filter(|j| j.principal == *principal)
                    .collect();
                publish(&state, principal, told, mine).await;
            }
        }
    });
}

/// What makes a session worth telling again. Each answer of the Executor moves its heartbeat in
/// every summary; that alone changes nothing about a session.
fn fingerprint(v: &Value) -> String {
    let mut v = v.clone();
    if let Some(executor) = v
        .pointer_mut("/lifecycle/executor")
        .and_then(Value::as_object_mut)
    {
        executor.remove("last_heartbeat_ms");
        executor.remove("failures");
    }
    v.to_string()
}

async fn publish(state: &AppState, principal: &str, told: &mut Told, newcomers: Vec<&Join>) {
    // Nobody to tell what was told before: start over, so nothing old is kept.
    if told.browsers.is_empty() {
        *told = Told::default();
    }
    let view = match project(state, principal, Which::Window(&told.ids)).await {
        Ok(view) => view,
        // Said by the pings that stop: a browser that hears nothing marks what it shows as old.
        Err((_, body)) => {
            eprintln!("[agent-hq-server] workspace stream: {}", body.0);
            told.browsers.clear();
            return;
        }
    };
    let executor = json!(super::executor_seen(state).link.as_str());

    // A change tells what is new or different, never what is gone. A session the account may not
    // see any more (E05.5.1.1) is taken from its browsers by saying the whole again.
    // Looked at over all of them: a browser may have read further back than the stream tells.
    if !told.held.is_subset(&view.held) {
        told.browsers.retain_mut(|b| {
            b.seq += 1;
            let snapshot = json!({
                "kind": "snapshot",
                "principal": principal,
                "seq": b.seq,
                "sessions": view.sessions,
                "next": view.next,
                "counts": view.counts,
                "attention": view.attention,
                "executor": executor,
            });
            b.frames.try_send(snapshot.to_string()).is_ok()
        });
        told.sessions.clear();
        told.ids.clear();
        for v in &view.sessions {
            let id = v["id"].as_str().unwrap_or("").to_string();
            told.sessions.insert(id.clone(), fingerprint(v));
            told.ids.insert(id);
        }
        told.counts = view.counts.clone();
        told.attention = view.attention.clone();
        told.executor = executor.clone();
    }

    let mut delta = serde_json::Map::new();
    let changed: Vec<&Value> = view
        .sessions
        .iter()
        .filter(|v| {
            let id = v["id"].as_str().unwrap_or("");
            told.sessions.get(id) != Some(&fingerprint(v))
        })
        .collect();
    if !changed.is_empty() {
        delta.insert("sessions".into(), json!(changed));
    }
    for (key, now, before) in [
        ("counts", &view.counts, &told.counts),
        ("attention", &view.attention, &told.attention),
        ("executor", &executor, &told.executor),
    ] {
        if now != before {
            delta.insert(key.into(), now.clone());
        }
    }
    if !delta.is_empty() {
        delta.insert("kind".into(), json!("delta"));
        told.browsers.retain_mut(|b| {
            b.seq += 1;
            delta.insert("seq".into(), json!(b.seq));
            // A browser that does not keep up is let go: it reconnects and starts anew.
            b.frames
                .try_send(Value::Object(delta.clone()).to_string())
                .is_ok()
        });
    }
    for v in &view.sessions {
        let id = v["id"].as_str().unwrap_or("").to_string();
        told.sessions.insert(id.clone(), fingerprint(v));
        told.ids.insert(id);
    }
    told.held = view.held.clone();
    told.counts = view.counts.clone();
    told.attention = view.attention.clone();
    told.executor = executor.clone();

    for join in newcomers {
        let snapshot = json!({
            "kind": "snapshot",
            "principal": principal,
            "seq": 1,
            "sessions": view.sessions,
            "next": view.next,
            "counts": view.counts,
            "attention": view.attention,
            "executor": executor,
        });
        if join.frames.try_send(snapshot.to_string()).is_ok() {
            told.browsers.push(Browser {
                frames: join.frames.clone(),
                seq: 1,
            });
        }
    }
}

/// One browser on the stream. The login is checked again while it listens: a logout or a
/// revocation ends it.
pub(super) async fn serve(
    mut socket: WebSocket,
    state: AppState,
    headers: HeaderMap,
    principal: String,
) {
    let Some(joins) = JOINS.get() else {
        return;
    };
    let (frames, mut rx) = mpsc::channel(BACKLOG);
    if joins
        .send(Join {
            principal: principal.clone(),
            frames,
        })
        .is_err()
    {
        return;
    }
    let mut watch = LoginWatch::new(headers, principal);
    let mut ping = tokio::time::interval(PING);
    ping.tick().await;
    loop {
        let out = tokio::select! {
            frame = rx.recv() => match frame {
                Some(frame) => frame,
                None => break,
            },
            _ = ping.tick() => json!({"kind": "ping"}).to_string(),
            // The browser says nothing; only its going away is of interest.
            heard = socket.recv() => match heard {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => continue,
            },
        };
        // Asked before each frame, so nothing that happened after a logout is sent.
        // A revocation is said first: the browser ends the login on it.
        if !watch.stands(&state).await && !out.contains(r#""kind":"revoked""#) {
            break;
        }
        let sent = tokio::time::timeout(PING, socket.send(Message::Text(out.into()))).await;
        if !matches!(sent, Ok(Ok(()))) {
            break;
        }
    }
}
