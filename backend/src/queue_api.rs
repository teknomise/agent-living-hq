//! The scheduler (E04.03): lets waiting instructions go, one after the other. Included from
//! `agent-hq-server.rs`.
//!
//! `pass` is the only caller of `admit_queued`, and one pass runs at a time in this process. That is
//! for order and economy; that nothing is let go twice is the registry's doing, also with several
//! processes. A pass looks at everything that waits, in order, and lets go whatever can go:
//!
//! * the same workspace, or one inside the other: strictly in order;
//! * the host has no room: nobody goes. All shares are cut from one policy, so nobody further back
//!   would fit either, and the first one is the first to go when there is room;
//! * anything else that keeps one entry back (its workspace is taken or gone, its owner is revoked)
//!   keeps nobody else back.
//!
//! It never sends anything again. What was let go and certainly not sent goes back to its place.

use super::app_stream;
use super::attention_api;
use super::sessions_api::{
    dispatch_attempt, holders_changed, resolve_workspace_dir, route_of, ApiResult, Room,
};
use super::{is_revoked, AppState};
use agent_hq_backend::journal::Journal;
use agent_hq_backend::queue_store::{Admitted, QueueOut, WriterOut};
use agent_hq_backend::quota::{self, Limit};
use agent_hq_backend::resources::Reason;
use agent_hq_backend::session_state::{AttemptPhase, TRANSIENT_REFUSALS};
use agent_hq_backend::session_store::Holder;
use agent_hq_backend::workspace::Place;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

static PASS: Mutex<()> = Mutex::const_new(());
static BELL: Notify = Notify::const_new();

/// How long a request waits for its turn to look; then it answers "queued" and the loop goes on.
const TURN: Duration = Duration::from_secs(5);
/// Between two looks without a bell: while something waits, and otherwise.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_secs(15);

/// The longest pause between two tries of what the Executor refuses.
const BACKOFF_MAX_MS: i64 = 30_000;

/// Doubles with every refusal of the same entry, up to `BACKOFF_MAX_MS`.
pub(super) fn backoff_ms(state: &AppState, tries: i64) -> i64 {
    let doubled = state.queue_backoff_ms << tries.clamp(0, 16);
    doubled.clamp(state.queue_backoff_ms, BACKOFF_MAX_MS)
}

/// What the Executor said when it refused an entry that now waits to be tried again.
fn backing_off(e: &QueueOut) -> Option<Reason> {
    if e.not_before_ms <= agent_hq_backend::events::now_ms() as i64 {
        return None;
    }
    let code = TRANSIENT_REFUSALS.iter().find(|c| **c == e.refused_code)?;
    Some(reason(code, "executor"))
}

/// Something ended or was cancelled: look now.
pub(super) fn ring() {
    BELL.notify_one();
    app_stream::changed();
}

fn reason(code: &'static str, resource: &'static str) -> Reason {
    Reason {
        code,
        resource,
        needed: None,
        available: None,
    }
}

/// What the host says to everybody who waits.
enum Host {
    Open(Room),
    Closed(Vec<Reason>),
}

impl Host {
    async fn look(state: &AppState) -> Self {
        if state.queue_paused {
            return Self::Closed(vec![reason("MAINTENANCE", "scheduler")]);
        }
        match Room::now(state).await {
            Err(reasons) => Self::Closed(reasons),
            Ok(room) => Self::Open(room),
        }
    }
}

/// The observed limit that keeps an entry from its provider now (E04.10). Where nothing is known,
/// nothing is held.
async fn provider_hold<'a>(
    state: &AppState,
    journal: &Journal,
    e: &QueueOut,
    limits: &'a [Limit],
    routes: &mut HashMap<String, Option<String>>,
    now: i64,
) -> Result<Option<&'a Limit>, String> {
    if !limits.iter().any(|l| l.holds(now)) {
        return Ok(None);
    }
    let session = journal.get_agent_session(&e.hq_session_id).await?;
    let model = session.map(|s| s.model).unwrap_or_default();
    // Asked only where it decides something: a session without a model, and a default held back.
    let default_held = limits.iter().any(|l| l.holds(now) && !l.routes.is_empty());
    if model.is_empty() && default_held && !routes.contains_key(&e.workspace_id) {
        let route = route_of(state, journal, &e.workspace_id).await;
        routes.insert(e.workspace_id.clone(), route);
    }
    let route = routes.get(&e.workspace_id).and_then(|r| r.as_deref());
    Ok(limits
        .iter()
        .find(|l| l.holds(now) && l.applies(&model, route)))
}

/// What lifting the hold on `model` would let go (E05 batch 3.3): the caller's sessions whose
/// queued work waits for it now, and whether work of another account waits for it too.
pub(super) async fn quota_reach(
    state: &AppState,
    journal: &Journal,
    principal: &str,
    model: &str,
) -> Result<(usize, bool), String> {
    let now = agent_hq_backend::events::now_ms() as i64;
    let limits = journal.limits().await.map_err(|e| format!("{e:?}"))?;
    let of_model: Vec<Limit> = limits.into_iter().filter(|l| l.model == model).collect();
    let mut routes = HashMap::new();
    let mut own = std::collections::HashSet::new();
    let mut shared = false;
    for e in journal.waiting().await? {
        // Never let go, so it keeps nothing for anybody.
        if is_revoked(state, &e.principal) {
            continue;
        }
        if provider_hold(state, journal, &e, &of_model, &mut routes, now)
            .await?
            .is_some()
        {
            if e.principal == principal {
                own.insert(e.hq_session_id);
            } else {
                shared = true;
            }
        }
    }
    Ok((own.len(), shared))
}

/// Where an entry would write, or what about the entry itself keeps it back.
async fn place_of(
    state: &AppState,
    journal: &Journal,
    e: &QueueOut,
) -> Result<Result<(String, Place), Reason>, String> {
    if is_revoked(state, &e.principal) {
        return Ok(Err(reason("OWNER_REVOKED", "principal")));
    }
    let gone = || reason("WORKSPACE_UNAVAILABLE", "workspace");
    let found = journal.get_workspace(&e.workspace_id).await?;
    let Some(w) = found.filter(|w| w.owner_principal == e.principal) else {
        return Ok(Err(gone()));
    };
    // Resolved now, not when the work was queued: links and directories may have changed since.
    let Ok(dir) = resolve_workspace_dir(state, &w.canonical_path) else {
        return Ok(Err(gone()));
    };
    let root = state.workspace_root.clone().unwrap_or_default();
    Ok(Place::of(&root.join(&dir))
        .map(|place| (dir, place))
        .map_err(|_| gone()))
}

/// Whether somebody holds this place, and whether that is somebody whose end is not proven.
fn taken_by(
    place: &Place,
    writers: &[WriterOut],
    unproven: impl Fn(&str) -> bool,
) -> Option<Reason> {
    let mut busy = None;
    for w in writers.iter().filter(|w| w.place().overlaps(place)) {
        if unproven(&w.attempt_id) {
            return Some(reason("WORKSPACE_UNRESOLVED", "workspace"));
        }
        busy = Some(reason("WORKSPACE_BUSY", "workspace"));
    }
    busy
}

#[derive(Default)]
struct Round {
    waiting: usize,
    /// Why the entry somebody asks about still waits.
    held: Option<Vec<Reason>>,
}

/// What was let go and certainly never sent, because whoever let it go is gone.
async fn put_back_unsent(journal: &Journal) -> Result<(), String> {
    for a in journal.list_open_attempts().await? {
        let unsent =
            a.attempt_phase() == AttemptPhase::Requested && a.executor_session_id.is_empty();
        if unsent && journal.requeue_unsent(&a.attempt_id).await? {
            eprintln!(
                "[agent-hq-server] {} was never sent; queued again",
                a.attempt_id
            );
        }
    }
    Ok(())
}

/// Debug builds only: lets a test open the gap between two entries of one round that otherwise
/// needs a loaded host. A release build has nothing here.
async fn pause_for_tests(why: &[Reason], in_round: usize) {
    #[cfg(debug_assertions)]
    if in_round > 1 && why.iter().any(|r| r.resource == "provider") {
        if let Some(ms) = std::env::var("AHQ_TEST_PAUSE_AFTER_PROVIDER_HOLD_MS")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (why, in_round);
}

/// `asked` = the entry a request asks about; `answer` gets what became of sending it, if that is not
/// simply "sent". It is kept also when the round itself fails later on.
async fn round(
    state: &AppState,
    journal: &Journal,
    asked: Option<&str>,
    answer: &mut Option<ApiResult>,
) -> Result<Round, String> {
    let mut out = Round::default();
    // Before anything is let go: nothing of a revoked account may start.
    super::enforce_stored_revocations(state).await;
    put_back_unsent(journal).await?;
    let entries = journal.waiting().await?;
    let mut held: Vec<(QueueOut, Limit)> = Vec::new();
    if entries.is_empty() {
        attention_api::quota_waits(journal, &held).await;
        return Ok(out);
    }
    let mut host = Host::look(state).await;
    let mut writers = journal.held_writers().await?;
    let mut ahead: Vec<Place> = Vec::new();
    let mut routes = HashMap::new();
    // One clock for the whole round. Read per entry, a hold that ran out between two of them held
    // the one in front and let the one behind it pass.
    let now = agent_hq_backend::events::now_ms() as i64;
    for e in &entries {
        // Its place is its own while it backs off; what refused it would refuse the others too.
        if let Some(refused) = backing_off(e) {
            host = Host::Closed(vec![refused]);
        }
        // Read for each entry: what the one before ran into holds this one back.
        let limits = journal.limits().await.map_err(|e| format!("{e:?}"))?;
        let limit = provider_hold(state, journal, e, &limits, &mut routes, now).await?;
        if let Some(l) = limit {
            held.push((e.clone(), l.clone()));
        }
        let place = match limit {
            Some(l) => Err(reason(quota::hold_code(&l.status), "provider")),
            None => place_of(state, journal, e).await?,
        };
        let why = match place {
            Err(hold) => vec![hold],
            Ok((dir, place)) => {
                if ahead.iter().any(|p| p.overlaps(&place)) {
                    ahead.push(place);
                    vec![reason("WORKSPACE_QUEUED", "workspace")]
                } else {
                    match try_one(journal, e, &place, &host, &writers).await? {
                        None => continue,
                        Some(why) if !why.is_empty() => {
                            let of_host: Vec<Reason> = why
                                .iter()
                                .filter(|r| r.resource != "workspace")
                                .cloned()
                                .collect();
                            if !of_host.is_empty() {
                                host = Host::Closed(of_host);
                            }
                            ahead.push(place);
                            why
                        }
                        Some(_) => {
                            let told = send(state, journal, e, &dir).await?;
                            if asked == Some(e.attempt_id.as_str()) {
                                *answer = told;
                            }
                            host = Host::look(state).await;
                            writers = journal.held_writers().await?;
                            let now = journal.get_attempt(&e.attempt_id).await?;
                            if now.is_none_or(|a| a.attempt_phase() != AttemptPhase::Queued) {
                                continue;
                            }
                            // It could not be sent and is back at its place.
                            ahead.push(place);
                            let back = journal.queue_entry(&e.attempt_id).await?;
                            match back.as_ref().and_then(backing_off) {
                                Some(refused) => {
                                    host = Host::Closed(vec![refused.clone()]);
                                    vec![refused]
                                }
                                None => vec![reason("EXECUTOR_UNAVAILABLE", "executor")],
                            }
                        }
                    }
                }
            }
        };
        pause_for_tests(&why, entries.len()).await;
        attention_api::queue_waits(state, journal, e, &why).await;
        out.waiting += 1;
        journal.note_waiting(e, &json!(why).to_string()).await?;
        if asked == Some(e.attempt_id.as_str()) {
            out.held = Some(why);
        }
    }
    attention_api::quota_waits(journal, &held).await;
    Ok(out)
}

/// `Some(reasons)`: it waits. `Some(nothing)`: it was let go. `None`: it did not wait any more.
async fn try_one(
    journal: &Journal,
    e: &QueueOut,
    place: &Place,
    host: &Host,
    writers: &[WriterOut],
) -> Result<Option<Vec<Reason>>, String> {
    let unproven =
        |open: &[Holder], id: &str| open.iter().any(|h| h.attempt_id == id && h.is_unresolved());
    let room = match host {
        Host::Open(room) => room,
        Host::Closed(reasons) => {
            let open = journal.list_open_attempts().await?;
            let open: Vec<Holder> = open.iter().map(Holder::from).collect();
            let mut why: Vec<Reason> = taken_by(place, writers, |id| unproven(&open, id))
                .into_iter()
                .collect();
            why.extend(reasons.iter().cloned());
            return Ok(Some(why));
        }
    };
    let decide = |open: &[Holder], writers: &[WriterOut]| {
        let taken = taken_by(place, writers, |id| unproven(open, id));
        match (taken, room.admit(open)) {
            (None, admitted) => admitted,
            (Some(w), Ok(_)) => Err(vec![w]),
            (Some(w), Err(rest)) => Err([vec![w], rest].concat()),
        }
    };
    Ok(
        match journal.admit_queued(&e.attempt_id, place, &decide).await? {
            Admitted::Yes => Some(Vec::new()),
            Admitted::No(why) => Some(why),
            Admitted::Gone => None,
        },
    )
}

/// Send what was let go. `Some` = the Executor refused it (settled as never started), or what came of
/// it could not be stored.
async fn send(
    state: &AppState,
    journal: &Journal,
    e: &QueueOut,
    dir: &str,
) -> Result<Option<ApiResult>, String> {
    let session = journal.get_agent_session(&e.hq_session_id).await?;
    let attempt = journal.get_attempt(&e.attempt_id).await?;
    let (Some(session), Some(attempt)) = (session, attempt) else {
        return Err(format!("{} vanished", e.attempt_id));
    };
    Ok(
        dispatch_attempt(state, &e.principal, &session, &attempt, dir)
            .await
            .err(),
    )
}

/// One look for the request that just queued `attempt_id`. `Some` = its own dispatch was refused.
pub(super) async fn pass_for(state: &AppState, attempt_id: &str) -> Option<ApiResult> {
    let journal = state.journal.clone()?;
    let Ok(_turn) = tokio::time::timeout(TURN, PASS.lock()).await else {
        ring();
        return None;
    };
    let mut answer = None;
    let mut done = round(state, &journal, Some(attempt_id), &mut answer).await;
    // Whoever is in the way may have ended a moment ago.
    if matches!(&done, Ok(r) if r.held.as_ref().is_some_and(|why| in_the_way(why)))
        && holders_changed(state).await
    {
        done = round(state, &journal, Some(attempt_id), &mut answer).await;
    }
    match done {
        Ok(r) if r.waiting == 0 => {}
        Ok(_) => ring(),
        Err(m) => {
            eprintln!("[agent-hq-server] scheduler: {m}");
            ring();
        }
    }
    answer
}

fn in_the_way(why: &[Reason]) -> bool {
    why.iter()
        .any(|r| r.is_about_slots() || r.code == "WORKSPACE_BUSY")
}

/// Runs for as long as the server does.
pub(super) async fn spawn_scheduler(state: AppState) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    if let Err(m) = put_back_unsent(&journal).await {
        eprintln!("[agent-hq-server] scheduler: {m}");
    }
    tokio::spawn(async move {
        let mut trouble = String::new();
        loop {
            let done = {
                let _turn = PASS.lock().await;
                round(&state, &journal, None, &mut None).await
            };
            let pause = match done {
                Ok(r) => {
                    trouble.clear();
                    if r.waiting > 0 {
                        LOOK_AGAIN
                    } else {
                        IDLE
                    }
                }
                Err(m) => {
                    if m != trouble {
                        eprintln!("[agent-hq-server] scheduler: {m}");
                    }
                    trouble = m;
                    LOOK_AGAIN
                }
            };
            attention_api::sweep(&state).await;
            app_stream::changed();
            tokio::select! {
                () = BELL.notified() => {}
                () = state.executor_back.notified() => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    });
}

/// `position` counts everything that waits, also the work of others; whose that is, is not told.
pub(super) fn queue_view(e: &QueueOut, position: Option<usize>) -> Value {
    let reasons: Value = serde_json::from_str(&e.reasons_json).unwrap_or(json!([]));
    let waits = e.state == "WAITING";
    let time = |t: i64| (t > 0).then_some(t);
    json!({
        "entry_id": e.entry_id,
        "attempt_id": e.attempt_id,
        "command_id": e.command_id,
        "state": e.state,
        "position": position,
        "priority": e.priority,
        "enqueued_ms": e.enqueued_ms,
        "decided_ms": time(e.decided_ms),
        "reason": if waits { reasons[0]["code"].clone() } else { Value::Null },
        "reasons": if waits { reasons } else { json!([]) },
        "checked_ms": time(e.checked_ms),
        "need": (e.need_pids > 0).then(|| json!({
            "cpu_milli": e.need_cpu_milli,
            "memory_bytes": e.need_memory_bytes,
            "pids": e.need_pids,
        })),
    })
}

/// The reservation of the workspace. Its path is not told: the server knows it, the browser has the
/// name.
pub(super) fn writer_view(w: &WriterOut) -> Value {
    json!({
        "attempt_id": w.attempt_id,
        "state": w.state.to_lowercase(),
        "generation": w.generation,
        "executor_instance_id": w.executor_instance_id,
        "acquired_ms": w.acquired_ms,
        "released_ms": (w.released_ms > 0).then_some(w.released_ms),
        "release_reason": (!w.release_reason.is_empty()).then_some(&w.release_reason),
    })
}
