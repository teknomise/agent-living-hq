//! Session registry persistence (SurrealDB). Schema and historical data: `session_migrations`;
//! statements, error classification and retry: `db`.
//!
//! E04.01 (v4) turns the E03 tables into the persistent session registry: typed execution /
//! connection state with a validated state machine (`session_state`), the executor
//! instance/generation recorded per attempt, and a database-enforced "one active attempt per
//! session" claim (`session_active_attempt`, unique on `sid`) created and released in the same
//! transaction as the attempt itself.
//!
//! R2B (v6): session + attempts + claim are ONE aggregate, versioned by `agent_session.registry_rev`.
//! Every write reads the aggregate, decides in Rust, and commits session, attempt and claim in one
//! transaction that is conditional on the revision it read; a lost race re-reads and decides again.
//! The session's execution state is never written on its own: it is the projection of the attempt
//! that holds the claim (or of the latest attempt when none does), so an event of an older attempt
//! cannot reach it. No Executor call ever happens inside a transaction.
//!
//! Identity separation (AHQ-E03 §T3):
//!   Agent Profile  != Agent HQ session (`agent_session.sid`)
//!                  != native OpenCode session (`native_session_id`, observed from the runtime)
//!                  != execution attempt (`execution_attempt`, one Executor spawn each).
//! Nothing here is invented: native id / model stay empty (=> UNVERIFIED / unknown) until the
//! runtime reports them; phases come from the Executor, never from the browser.

use crate::command_ledger::{
    command_digest, follow_attempt, CommandKind, CommandState, NewCommand, CREATE_COMMAND,
};
use crate::db::{retrying, DbError, Run, Stop};
use crate::journal::Journal;
use crate::queue_store::{Enqueue, ENQUEUE, RELEASE_WRITER};
use crate::request_identity::{RecordedRequest, RequestMatch, RequestPayload};
use crate::resources::Amounts;
use crate::session_state::{
    AttemptFacts, AttemptPhase, ConnectionState, EvidenceSource, ExecutionState, RegistryError,
    TerminalEvidence,
};
use surrealdb::types::SurrealValue;

#[derive(Debug, Clone, SurrealValue)]
pub struct AgentSessionOut {
    pub sid: String,
    pub owner_principal: String,
    pub client_request_id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub runtime: String,
    pub native_session_id: String,
    pub model: String,
    pub status: String,
    pub title: String,
    pub created_ms: i64,
    pub last_activity_ms: i64,
    pub event_cursor: i64,
    /// E03.07: objective / scope / acceptance criteria / revision / profile (JSON text, may be empty).
    pub work_context_json: String,
    /// E04.01 identity: the agent profile this session runs as (empty = not recorded, E03 row
    /// without a profile in its work context).
    pub profile_principal: String,
    pub profile_revision: i64,
    /// E04.01: `none | connected | unreachable | unknown` (see `ConnectionState`).
    pub connection_state: String,
    /// E04.01: last time HQ successfully observed the runtime for this session (0 = never).
    pub last_observed_ms: i64,
    /// E04.01: bumped on every registry state change (optimistic-concurrency token).
    pub registry_rev: i64,
}

impl AgentSessionOut {
    /// Typed execution state; a stored value outside the state machine reads as `Unknown`.
    pub fn execution_state(&self) -> ExecutionState {
        ExecutionState::parse(&self.status).unwrap_or(ExecutionState::Unknown)
    }

    pub fn connection(&self) -> ConnectionState {
        ConnectionState::parse(&self.connection_state).unwrap_or(ConnectionState::Unknown)
    }
}

#[derive(Debug, Clone, SurrealValue)]
pub struct AttemptOut {
    pub attempt_id: String,
    pub sid: String,
    pub attempt_no: i64,
    pub executor_session_id: String,
    pub command_id: String,
    pub client_request_id: String,
    pub prompt: String,
    pub phase: String,
    pub native_session_id: String,
    pub started_ms: i64,
    pub ended_ms: i64,
    pub last_seq: i64,
    pub output: String,
    pub output_truncated: bool,
    pub exit_json: String,
    pub report_json: String,
    pub spawn_count: i64,
    /// E03.07: workspace manifest taken at dispatch and the evidence computed at the end.
    pub baseline_json: String,
    pub evidence_json: String,
    /// The Executor's `ledger_epoch` at dispatch (the column and API field keep their E04.01
    /// name): a ledger ROLLBACK marker, not a process generation.
    /// 0 = not reported (E03 row, or a dispatch recovered by command id).
    pub executor_epoch: i64,
    /// R2B F2: Executor instance (boot) that spawned this attempt's process. Set once, with the
    /// first dispatch acknowledgement. Empty = unknown (row older than R2B); never guessed.
    pub executor_instance_id: String,
    /// E04.09: the boot of the host the process was spawned in. Empty = unknown, never guessed.
    pub host_boot_id: String,
    /// E04.02: the last thing that kept HQ from observing or proving this attempt:
    /// `{code, detail, since_ms, cleared_ms}`. An explanation, never evidence. Empty = none.
    pub disturbance_json: String,
    /// E04.05: what this attempt was given before it was sent, under which policy, and by which
    /// Executor's measurements. Held for as long as the attempt is open. 0 / empty = opened before
    /// E04.05, so nothing was recorded.
    pub res_cpu_milli: i64,
    pub res_memory_bytes: i64,
    pub res_pids: i64,
    pub res_policy_rev: String,
    pub res_instance_id: String,
}

/// A share of the host for one attempt, with the policy it was cut from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reservation {
    pub amounts: Amounts,
    pub policy_revision: String,
    pub executor_instance_id: String,
}

/// An open attempt, as far as admission is concerned.
#[derive(Debug, Clone, SurrealValue)]
pub struct Holder {
    pub attempt_id: String,
    pub phase: String,
    pub res_cpu_milli: i64,
    pub res_memory_bytes: i64,
    pub res_pids: i64,
}

impl From<&AttemptOut> for Reservation {
    fn from(a: &AttemptOut) -> Self {
        let n = |n: i64| u64::try_from(n).unwrap_or(0);
        Self {
            amounts: Amounts {
                cpu_milli: n(a.res_cpu_milli),
                memory_bytes: n(a.res_memory_bytes),
                pids: n(a.res_pids),
            },
            policy_revision: a.res_policy_rev.clone(),
            executor_instance_id: a.res_instance_id.clone(),
        }
    }
}

impl From<&AttemptOut> for Holder {
    fn from(a: &AttemptOut) -> Self {
        Self {
            attempt_id: a.attempt_id.clone(),
            phase: a.phase.clone(),
            res_cpu_milli: a.res_cpu_milli,
            res_memory_bytes: a.res_memory_bytes,
            res_pids: a.res_pids,
        }
    }
}

impl Holder {
    pub fn is_unresolved(&self) -> bool {
        matches!(
            AttemptPhase::from_executor(&self.phase),
            AttemptPhase::Unknown | AttemptPhase::CancelUnverified
        )
    }
}

impl AttemptOut {
    pub fn attempt_phase(&self) -> AttemptPhase {
        AttemptPhase::from_executor(&self.phase)
    }
}

/// How a registry write learned about the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    /// No runtime contact (state derived locally): the connection state is left as it was.
    Local,
    /// The Executor answered a query for the live attempt just now.
    Executor,
    /// The Executor could not be queried for the live attempt.
    ExecutorUnreachable,
}

/// Everything needed to register a session with its first attempt (see `register_session`).
pub struct NewSession<'a> {
    pub sid: &'a str,
    pub owner: &'a str,
    pub client_request_id: &'a str,
    pub workspace_id: &'a str,
    pub workspace_name: &'a str,
    pub title: &'a str,
    pub prompt: &'a str,
    pub attempt_id: &'a str,
    pub command_id: &'a str,
    pub work_context_json: &'a str,
    /// Task scope and acceptance criteria exactly as requested (part of the request identity).
    pub scope: Option<&'a str>,
    pub acceptance: Option<&'a str>,
    pub profile_principal: &'a str,
    pub profile_revision: i64,
}

impl NewSession<'_> {
    pub fn payload(&self) -> RequestPayload<'_> {
        RequestPayload {
            workspace_id: self.workspace_id,
            prompt: self.prompt,
            scope: self.scope,
            acceptance: self.acceptance,
        }
    }
}

#[derive(Debug)]
pub enum RegisterOutcome {
    Created,
    /// The very same request was registered before: its session.
    Replayed(Box<AgentSessionOut>),
    /// This owner used the `client_request_id` for a different request.
    RequestIdReused,
    /// This owner used the `client_request_id` for session `sid`, but that historical record does
    /// not hold enough to tell whether it is the same request.
    NotComparable {
        sid: String,
        why: &'static str,
    },
}

pub struct NewAttempt<'a> {
    pub attempt_id: &'a str,
    pub sid: &'a str,
    pub attempt_no: i64,
    pub command_id: &'a str,
    pub client_request_id: &'a str,
    pub prompt: &'a str,
    pub native_session_id: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenOutcome {
    Opened,
    /// Another attempt of this session still holds the active slot (it is running or starting).
    ActiveAttempt,
    /// An earlier attempt is unresolved (`UNKNOWN` / `CANCEL_UNVERIFIED`): its process may still
    /// be alive, so no new execution may start (R2A F1). Also a session whose claim or attempts
    /// contradict each other (R2C F7).
    Unresolved,
    /// This `client_request_id` already opened an attempt on the session.
    DuplicateRequest,
    /// The attempt number is not the next one of this session (R2B F10): nothing was opened.
    NumberMismatch {
        expected: i64,
    },
}

/// Who produced a runtime report, as stated by the Executor itself.
#[derive(Debug, Clone, Copy)]
pub struct Reporter<'a> {
    pub executor_session_id: &'a str,
    /// Executor instance that answered.
    pub instance_id: &'a str,
    /// Executor instance that spawned the process the answer is about (its ledger's record).
    pub spawn_instance_id: &'a str,
}

/// One observation of one attempt. Applied atomically to attempt, session and claim.
#[derive(Debug, Clone, Copy)]
pub struct AttemptReport<'a> {
    pub attempt_id: &'a str,
    pub to: AttemptPhase,
    /// `None` = decided locally by the Control Plane (no Executor answer involved).
    pub reporter: Option<Reporter<'a>>,
    /// Registry revision read BEFORE the Executor was asked. When set, the report is refused with
    /// `Conflict` if anything newer was written meanwhile, even if the state value is the same.
    pub basis_rev: Option<i64>,
    pub native_session_id: &'a str,
    pub model: &'a str,
    pub last_seq: i64,
    pub output: &'a str,
    pub output_truncated: bool,
    pub exit_json: &'a str,
    pub report_json: &'a str,
    pub evidence: Option<&'a TerminalEvidence>,
    pub obs: Observation,
}

/// The columns of an attempt the registry needs to decide (no transcript).
#[derive(Debug, Clone, SurrealValue)]
pub(crate) struct AttemptHead {
    pub(crate) attempt_id: String,
    attempt_no: i64,
    phase: String,
    pub(crate) command_id: String,
    client_request_id: String,
    executor_session_id: String,
    executor_instance_id: String,
    host_boot_id: String,
    started_ms: i64,
}

impl AttemptHead {
    pub(crate) fn attempt_phase(&self) -> AttemptPhase {
        AttemptPhase::from_executor(&self.phase)
    }
}

/// Consistent snapshot of a session, its attempts (ascending) and its claim.
pub(crate) struct Aggregate {
    pub(crate) session: AgentSessionOut,
    attempts: Vec<AttemptHead>,
    claim: Option<ActiveClaim>,
}

impl Aggregate {
    fn head(&self, attempt_id: &str) -> Option<&AttemptHead> {
        self.attempts.iter().find(|a| a.attempt_id == attempt_id)
    }

    /// The attempt the session state speaks for: the claim holder, else the latest. A claim that
    /// points outside this session yields `None` (nothing may write the session state).
    pub(crate) fn current(&self) -> Option<&AttemptHead> {
        match &self.claim {
            Some(c) => self.head(&c.attempt_id),
            None => self.attempts.last(),
        }
    }

    /// Session state after `attempt_id` moves to `to`; `None` = this attempt does not decide it.
    pub(crate) fn projection_after(
        &self,
        attempt_id: &str,
        to: AttemptPhase,
    ) -> Option<ExecutionState> {
        if self.current()?.attempt_id != attempt_id {
            return None;
        }
        if !to.is_ended() {
            return Some(ExecutionState::for_phase(to));
        }
        // The claim is released with this write. A session never settles next to another
        // unresolved attempt (possible only in legacy data).
        if self
            .attempts
            .iter()
            .any(|a| a.attempt_id != attempt_id && a.attempt_phase().is_unresolved())
        {
            return None;
        }
        let latest = self.attempts.last()?;
        Some(ExecutionState::for_phase(
            if latest.attempt_id == attempt_id {
                to
            } else {
                latest.attempt_phase()
            },
        ))
    }

    /// Bind values for `SESSION_SET`. `to = None` leaves the execution state alone.
    pub(crate) fn session_vars(
        &self,
        to: Option<ExecutionState>,
        w: &SessionFacts<'_>,
    ) -> SessionVars {
        let s = &self.session;
        let target = to.unwrap_or(s.execution_state());
        let live = !target.is_settled()
            && !matches!(target, ExecutionState::Created | ExecutionState::Queued);
        let connection = match w.obs {
            _ if !live => ConnectionState::None,
            Observation::Executor => ConnectionState::Connected,
            Observation::ExecutorUnreachable => ConnectionState::Unreachable,
            Observation::Local => s.connection(),
        };
        let now = crate::events::now_ms() as i64;
        SessionVars {
            sid: s.sid.clone(),
            rev: s.registry_rev,
            st: to.map_or_else(|| s.status.clone(), |t| t.as_str().to_string()),
            conn: connection.as_str().to_string(),
            obs_ms: if w.obs == Observation::Executor {
                now
            } else {
                s.last_observed_ms
            },
            touch: to.is_some(),
            now,
            snative: w.native_session_id.to_string(),
            model: w.model.to_string(),
            cursor: w.event_cursor,
        }
    }
}

/// Session-level facts that travel with an attempt write.
pub(crate) struct SessionFacts<'a> {
    native_session_id: &'a str,
    model: &'a str,
    event_cursor: i64,
    obs: Observation,
}

impl SessionFacts<'_> {
    pub(crate) const NONE: SessionFacts<'static> = SessionFacts {
        native_session_id: "",
        model: "",
        event_cursor: 0,
        obs: Observation::Local,
    };
}

#[derive(Debug, Clone, SurrealValue)]
pub(crate) struct SessionVars {
    sid: String,
    rev: i64,
    st: String,
    conn: String,
    obs_ms: i64,
    touch: bool,
    now: i64,
    snative: String,
    model: String,
    cursor: i64,
}

/// First statement of every registry transaction: advance the aggregate revision and write the
/// session projection, or abort because somebody else wrote since it was read. All writers update
/// this one row, so the database serialises them.
pub(crate) const SESSION_GUARD: &str = "LET $guard = (UPDATE agent_session SET status=$st, \
    connection_state=$conn, last_observed_ms=$obs_ms, \
    last_activity_ms = IF $touch THEN $now ELSE last_activity_ms END, \
    native_session_id = IF $snative != '' AND native_session_id = '' THEN $snative ELSE native_session_id END, \
    model = IF $model != '' THEN $model ELSE model END, \
    event_cursor = IF $cursor > event_cursor THEN $cursor ELSE event_cursor END, \
    registry_rev = $rev + 1 \
    WHERE sid=$sid AND (registry_rev ?? 0) = $rev RETURN sid); \
    IF array::len($guard) != 1 { THROW 'REGISTRY_REV_CONFLICT'; };";

#[derive(Debug, Clone, SurrealValue)]
pub struct ActiveClaim {
    pub sid: String,
    pub attempt_id: String,
    pub attempt_no: i64,
    pub claimed_ms: i64,
}

/// A traceable note the registry keeps about contradictory data it refuses to guess about.
#[derive(Debug, Clone, SurrealValue)]
pub struct RegistryDiagnostic {
    pub sid: String,
    pub attempt_id: String,
    pub code: String,
    pub detail: String,
    pub created_ms: i64,
}

/// One consistent reading of a session (`Journal::load_view`).
pub struct SessionRows {
    pub session: AgentSessionOut,
    pub attempts: Vec<AttemptOut>,
    pub claim: Option<ActiveClaim>,
    pub diagnostics: Vec<RegistryDiagnostic>,
    pub queue: Vec<crate::queue_store::QueueOut>,
    /// Everything that waits, in its order: for the place of this session in line.
    pub waiting: Vec<crate::queue_store::QueueOut>,
    pub writers: Vec<crate::queue_store::WriterOut>,
    pub attention: Vec<crate::attention::Attention>,
    pub commands: Vec<crate::command_ledger::CommandOut>,
}

#[derive(Debug, SurrealValue)]
struct SidRow {
    sid: String,
}

/// `AttemptPhase::is_ended` as a SurrealQL list (a test keeps the two equal). Everything else is
/// unresolved.
pub(crate) const ENDED_PHASES: &str = "'COMPLETED', 'FAILED', 'CANCELLED'";

const SESSION_COLS: &str =
    "sid, owner_principal, client_request_id, workspace_id, workspace_name, \
    runtime, native_session_id, model, status, title, created_ms, last_activity_ms, event_cursor, \
    work_context_json ?? '' AS work_context_json, \
    profile_principal ?? '' AS profile_principal, profile_revision ?? 0 AS profile_revision, \
    connection_state ?? 'unknown' AS connection_state, last_observed_ms ?? 0 AS last_observed_ms, \
    registry_rev ?? 0 AS registry_rev";
const ATTEMPT_COLS: &str = "attempt_id, sid, attempt_no, executor_session_id, command_id, \
    client_request_id, prompt, phase, native_session_id, started_ms, ended_ms, last_seq, output, \
    output_truncated, exit_json, report_json, spawn_count, baseline_json ?? '' AS baseline_json, \
    evidence_json ?? '' AS evidence_json, executor_epoch ?? 0 AS executor_epoch, \
    executor_instance_id ?? '' AS executor_instance_id, \
    host_boot_id ?? '' AS host_boot_id, \
    disturbance_json ?? '' AS disturbance_json, \
    res_cpu_milli ?? 0 AS res_cpu_milli, res_memory_bytes ?? 0 AS res_memory_bytes, \
    res_pids ?? 0 AS res_pids, res_policy_rev ?? '' AS res_policy_rev, \
    res_instance_id ?? '' AS res_instance_id";

/// Every admission changes this one row, so of two that looked at the same free room one has to look
/// again. Giving room back does not touch it: that can only make more of it.
pub(crate) const ROOM_GUARD: &str = "LET $room = (UPDATE resource_guard SET rev = $room_rev + 1 \
    WHERE name = 'host' AND rev = $room_rev RETURN rev); \
    IF array::len($room) != 1 { THROW 'REGISTRY_REV_CONFLICT'; };";
pub(crate) const ROOM_SET: &str =
    ", res_cpu_milli=$r_cpu, res_memory_bytes=$r_mem, res_pids=$r_pids, \
    res_policy_rev=$r_rev, res_instance_id=$r_inst";

impl Journal {
    pub async fn set_attempt_baseline(
        &self,
        attempt_id: &str,
        json: &str,
    ) -> Result<(), RegistryError> {
        self.set_attempt_text(
            "UPDATE execution_attempt SET baseline_json=$j WHERE attempt_id=$aid RETURN NONE;",
            attempt_id,
            json,
        )
        .await
    }

    /// Workspace evidence belongs to the moment the attempt ended: a late writer never replaces the
    /// evidence of an attempt that has already ended (R2B F3).
    pub async fn set_attempt_evidence(
        &self,
        attempt_id: &str,
        json: &str,
    ) -> Result<(), RegistryError> {
        self.set_attempt_text(
            &format!(
                "UPDATE execution_attempt SET evidence_json=$j \
                 WHERE attempt_id=$aid AND phase NOT IN [{ENDED_PHASES}] RETURN NONE;"
            ),
            attempt_id,
            json,
        )
        .await
    }

    /// Why this attempt cannot be observed or proven right now (`code`), or that this is over
    /// (`None`). Written only when it changes, so a lasting outage is one write, not one per look. It
    /// touches no state, no claim and no revision, and an ended attempt keeps what it had.
    pub async fn note_disturbance(
        &self,
        attempt: &AttemptOut,
        code: Option<&str>,
        detail: &str,
    ) -> Result<(), RegistryError> {
        let mut now: serde_json::Value =
            serde_json::from_str(&attempt.disturbance_json).unwrap_or_default();
        let active = now["cleared_ms"].is_null();
        let stamp = crate::events::now_ms();
        match code {
            Some(c) if active && now["code"] == c && now["detail"] == detail => return Ok(()),
            Some(c) => {
                let since = if active && now["code"] == c {
                    now["since_ms"].clone()
                } else {
                    stamp.into()
                };
                now = serde_json::json!({
                    "code": c, "detail": detail, "since_ms": since, "cleared_ms": null
                });
            }
            None if !now.is_object() || !active => return Ok(()),
            None => now["cleared_ms"] = stamp.into(),
        }
        self.set_attempt_text(
            &format!(
                "UPDATE execution_attempt SET disturbance_json=$j \
                 WHERE attempt_id=$aid AND phase NOT IN [{ENDED_PHASES}] RETURN NONE;"
            ),
            &attempt.attempt_id,
            &now.to_string(),
        )
        .await
    }

    /// Repeating it is harmless: it writes the same text under the same condition.
    async fn set_attempt_text(
        &self,
        sql: &str,
        attempt_id: &str,
        json: &str,
    ) -> Result<(), RegistryError> {
        retrying(|| async {
            self.client
                .query(sql)
                .bind(("j", json.to_string()))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    // ------------------------------------------------------------------ registration

    /// Register a new HQ session together with its first attempt and the active-attempt claim,
    /// in ONE transaction: there is never a session without an attempt. A `client_request_id` this
    /// owner already used never registers again: the earlier session is returned only for the very
    /// same request, anything else is refused (R2C F6).
    pub async fn register_session(
        &self,
        n: &NewSession<'_>,
    ) -> Result<RegisterOutcome, RegistryError> {
        self.register(n, None).await
    }

    /// The same, but the first instruction waits in the queue until it is let go (E04.03).
    pub async fn register_session_queued(
        &self,
        n: &NewSession<'_>,
        queued: &Enqueue,
    ) -> Result<RegisterOutcome, RegistryError> {
        self.register(n, Some(queued)).await
    }

    async fn register(
        &self,
        n: &NewSession<'_>,
        queued: Option<&Enqueue>,
    ) -> Result<RegisterOutcome, RegistryError> {
        let (phase, state, enqueue) = match queued {
            Some(_) => (AttemptPhase::Queued, ExecutionState::Queued, ENQUEUE),
            None => (AttemptPhase::Requested, ExecutionState::Created, ""),
        };
        let payload = n.payload();
        let digest = payload.digest();
        let now = crate::events::now_ms() as i64;
        let command_hash = command_digest(
            CommandKind::SessionCreate,
            &[n.workspace_id, n.sid, n.attempt_id, "", n.prompt],
        );
        let command = NewCommand {
            command_id: n.command_id,
            kind: CommandKind::SessionCreate,
            principal: n.owner,
            request_id: n.client_request_id,
            hq_session_id: n.sid,
            attempt_id: n.attempt_id,
            workspace_id: n.workspace_id,
            target: "",
            seq: 1,
            digest: &command_hash,
        };
        retrying(|| async {
            // Looked up in every round: the loser of a concurrent registration finds the winner.
            if let Some(earlier) = self
                .earlier_registration(n.owner, n.client_request_id, &payload)
                .await?
            {
                return Ok(match earlier {
                    // An unanswered round did commit after all.
                    RegisterOutcome::Replayed(s) if s.sid == n.sid => RegisterOutcome::Created,
                    other => other,
                });
            }
            let q = queued.copied().unwrap_or_default().vars(
                n.workspace_id,
                n.owner,
                n.profile_principal,
                n.profile_revision,
            );
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {CREATE_COMMAND} \
                     CREATE agent_session SET sid=$sid, owner_principal=$owner, \
                       client_request_id=$crid, workspace_id=$wid, workspace_name=$wname, \
                       runtime='opencode', native_session_id='', model='', status='{state}', \
                       title=$title, created_ms=$now, last_activity_ms=$now, event_cursor=0, \
                       work_context_json=$ctx, profile_principal=$pp, profile_revision=$pr, \
                       connection_state='none', last_observed_ms=0, registry_rev=1, \
                       request_digest=$digest; \
                     CREATE session_active_attempt SET sid=$sid, attempt_id=$aid, attempt_no=1, \
                       claimed_ms=$now; \
                     CREATE execution_attempt SET attempt_id=$aid, sid=$sid, attempt_no=1, \
                       executor_session_id='', command_id=$cmd, client_request_id=$crid, \
                       prompt=$prompt, phase='{phase}', native_session_id='', started_ms=$now, \
                       ended_ms=0, last_seq=0, output='', output_truncated=false, exit_json='', \
                       report_json='', spawn_count=0, executor_epoch=0; \
                     {enqueue} COMMIT TRANSACTION;"
                ))
                .bind(q)
                .bind(command.vars())
                .bind(("sid", n.sid.to_string()))
                .bind(("owner", n.owner.to_string()))
                .bind(("crid", n.client_request_id.to_string()))
                .bind(("wid", n.workspace_id.to_string()))
                .bind(("wname", n.workspace_name.to_string()))
                .bind(("title", n.title.to_string()))
                .bind(("now", now))
                .bind(("ctx", n.work_context_json.to_string()))
                .bind(("pp", n.profile_principal.to_string()))
                .bind(("pr", n.profile_revision))
                .bind(("digest", digest.clone()))
                .bind(("aid", n.attempt_id.to_string()))
                .bind(("cmd", n.command_id.to_string()))
                .bind(("prompt", n.prompt.to_string()))
                .run()
                .await?;
            Ok(RegisterOutcome::Created)
        })
        .await
    }

    /// What this owner's `client_request_id` already stands for, compared with `payload`. `None`:
    /// the id is unused. Requests of other owners are never looked at.
    pub async fn earlier_registration(
        &self,
        owner: &str,
        client_request_id: &str,
        payload: &RequestPayload<'_>,
    ) -> Result<Option<RegisterOutcome>, DbError> {
        #[derive(Debug, SurrealValue)]
        struct Recorded {
            sid: String,
            digest: String,
        }
        let mut resp = self
            .client
            .query(
                "SELECT sid, request_digest ?? '' AS digest FROM agent_session \
                 WHERE owner_principal=$owner AND client_request_id=$crid;",
            )
            .bind(("owner", owner.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .run()
            .await?;
        let found: Vec<Recorded> = resp.take(0)?;
        let Some(Recorded { sid, digest }) = found.into_iter().next() else {
            return Ok(None);
        };
        let Some(session) = self.get_agent_session(&sid).await? else {
            return Ok(None);
        };
        let first = self
            .find_attempt_by_request(&sid, client_request_id)
            .await?
            .filter(|a| a.attempt_no == 1);
        let verdict = payload.compare(&RecordedRequest {
            digest: &digest,
            workspace_id: &session.workspace_id,
            prompt: first.as_ref().map(|a| a.prompt.as_str()),
            work_context_json: &session.work_context_json,
        });
        Ok(Some(match verdict {
            RequestMatch::Same => RegisterOutcome::Replayed(Box::new(session)),
            RequestMatch::Different => RegisterOutcome::RequestIdReused,
            RequestMatch::Unknown(why) => RegisterOutcome::NotComparable { sid, why },
        }))
    }

    /// Consistent snapshot of the aggregate, or `None` when the session does not exist.
    pub(crate) async fn load_aggregate(&self, sid: &str) -> Result<Option<Aggregate>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "BEGIN TRANSACTION; \
                 SELECT {SESSION_COLS} FROM agent_session WHERE sid=$sid; \
                 SELECT attempt_id, attempt_no, phase, command_id, client_request_id, \
                   executor_session_id, executor_instance_id ?? '' AS executor_instance_id, \
                   host_boot_id ?? '' AS host_boot_id, started_ms FROM execution_attempt WHERE sid=$sid ORDER BY attempt_no ASC; \
                 SELECT sid, attempt_id, attempt_no, claimed_ms FROM session_active_attempt \
                   WHERE sid=$sid; \
                 COMMIT TRANSACTION;"
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        // Statement 0 is BEGIN.
        let sessions: Vec<AgentSessionOut> = resp.take(1)?;
        let attempts: Vec<AttemptHead> = resp.take(2)?;
        let claims: Vec<ActiveClaim> = resp.take(3)?;
        Ok(sessions.into_iter().next().map(|session| Aggregate {
            session,
            attempts,
            claim: claims.into_iter().next(),
        }))
    }

    /// The aggregate an attempt belongs to (an attempt never changes session).
    pub(crate) async fn load_for_attempt(
        &self,
        attempt_id: &str,
    ) -> Result<(Aggregate, AttemptHead), Stop> {
        let missing = || RegistryError::NotFound(attempt_id.to_string());
        let mut resp = self
            .client
            .query("SELECT sid FROM execution_attempt WHERE attempt_id=$aid;")
            .bind(("aid", attempt_id.to_string()))
            .run()
            .await?;
        let rows: Vec<SidRow> = resp.take(0).map_err(DbError::from)?;
        let sid = rows.into_iter().next().ok_or_else(missing)?.sid;
        let agg = self.load_aggregate(&sid).await?.ok_or_else(missing)?;
        let head = agg.head(attempt_id).cloned().ok_or_else(missing)?;
        Ok((agg, head))
    }

    /// Open a follow-up attempt: attempt, claim, session `starting` and revision commit together.
    /// This is the only way a settled session becomes `starting`. At most one attempt per session
    /// can be open no matter how many requests race; losing the race is a normal outcome.
    /// The session must exist and `attempt_no` must be its next number (R2B F10).
    pub async fn open_attempt(&self, a: &NewAttempt<'_>) -> Result<OpenOutcome, RegistryError> {
        self.open(a, None).await
    }

    /// The same, but the instruction waits in the queue until it is let go (E04.03).
    pub async fn open_attempt_queued(
        &self,
        a: &NewAttempt<'_>,
        queued: &Enqueue,
    ) -> Result<OpenOutcome, RegistryError> {
        self.open(a, Some(queued)).await
    }

    async fn open(
        &self,
        a: &NewAttempt<'_>,
        queued: Option<&Enqueue>,
    ) -> Result<OpenOutcome, RegistryError> {
        let (phase, state, enqueue) = match queued {
            Some(_) => (AttemptPhase::Queued, ExecutionState::Queued, ENQUEUE),
            None => (AttemptPhase::Requested, ExecutionState::Starting, ""),
        };
        retrying(|| async {
            let agg = self
                .load_aggregate(a.sid)
                .await?
                .ok_or_else(|| RegistryError::NotFound(a.sid.to_string()))?;
            if agg
                .attempts
                .iter()
                .any(|x| x.client_request_id == a.client_request_id)
            {
                return Ok(OpenOutcome::DuplicateRequest);
            }
            // The registry refuses on ANY unresolved attempt, with or without a claim row: a
            // missing claim in inconsistent data is never permission (R2A F1).
            if agg.attempts.iter().any(|o| {
                matches!(
                    o.attempt_phase(),
                    AttemptPhase::Unknown | AttemptPhase::CancelUnverified
                )
            }) {
                return Ok(OpenOutcome::Unresolved);
            }
            if agg
                .attempts
                .iter()
                .any(|o| o.attempt_phase().is_unresolved())
            {
                return Ok(OpenOutcome::ActiveAttempt);
            }
            // Damaged history (R2C F7): a claim nothing in this session accounts for, or a session
            // without any attempt. Nothing is running that could end it, so it stays closed.
            let Some(last) = agg.attempts.last().filter(|_| agg.claim.is_none()) else {
                return Ok(OpenOutcome::Unresolved);
            };
            let expected = last.attempt_no + 1;
            if a.attempt_no != expected {
                return Ok(OpenOutcome::NumberMismatch { expected });
            }
            let vars = agg.session_vars(Some(state), &SessionFacts::NONE);
            let s = &agg.session;
            let (owner, workspace) = (&s.owner_principal, &s.workspace_id);
            let q = queued.copied().unwrap_or_default();
            let q = q.vars(workspace, owner, &s.profile_principal, s.profile_revision);
            let command_hash = command_digest(
                CommandKind::SessionMessage,
                &[
                    workspace,
                    a.sid,
                    a.attempt_id,
                    a.native_session_id,
                    a.prompt,
                ],
            );
            let command = NewCommand {
                command_id: a.command_id,
                kind: CommandKind::SessionMessage,
                principal: owner,
                request_id: a.client_request_id,
                hq_session_id: a.sid,
                attempt_id: a.attempt_id,
                workspace_id: workspace,
                target: "",
                seq: a.attempt_no,
                digest: &command_hash,
            };
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} {CREATE_COMMAND} \
                     LET $open = (SELECT VALUE attempt_id FROM execution_attempt \
                       WHERE sid=$sid AND phase NOT IN [{ENDED_PHASES}]); \
                     IF array::len($open) > 0 {{ THROW 'UNRESOLVED_ATTEMPT'; }}; \
                     CREATE session_active_attempt SET sid=$sid, attempt_id=$aid, \
                       attempt_no=$no, claimed_ms=$now; \
                     CREATE execution_attempt SET attempt_id=$aid, sid=$sid, attempt_no=$no, \
                       executor_session_id='', command_id=$cmd, client_request_id=$crid, \
                       prompt=$prompt, phase='{phase}', native_session_id=$native, \
                       started_ms=$now, ended_ms=0, last_seq=0, output='', \
                       output_truncated=false, exit_json='', report_json='', spawn_count=0, \
                       executor_epoch=0; \
                     {enqueue} COMMIT TRANSACTION;"
                ))
                .bind(vars)
                .bind(q)
                .bind(command.vars())
                .bind(("aid", a.attempt_id.to_string()))
                .bind(("no", a.attempt_no))
                .bind(("cmd", a.command_id.to_string()))
                .bind(("crid", a.client_request_id.to_string()))
                .bind(("prompt", a.prompt.to_string()))
                .bind(("native", a.native_session_id.to_string()))
                .run()
                .await?;
            Ok(OpenOutcome::Opened)
        })
        .await
    }

    /// Whether this attempt may be sent to the Executor: it was never sent or answered for, it holds
    /// its session's claim, and nothing else in the session is unresolved. Historical data that
    /// does not satisfy all of it is only observed, never dispatched (R2C F7).
    pub async fn may_dispatch(&self, attempt_id: &str) -> Result<bool, RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            let holds_claim = agg
                .claim
                .as_ref()
                .is_some_and(|c| c.attempt_id == attempt_id);
            let alone = agg
                .attempts
                .iter()
                .all(|a| a.attempt_id == attempt_id || a.attempt_phase().is_ended());
            Ok(cur.attempt_phase() == AttemptPhase::Requested
                && cur.executor_session_id.is_empty()
                && holds_claim
                && alone)
        })
        .await
    }

    /// The attempt that currently holds the session's single active slot, if any.
    pub async fn active_claim(&self, sid: &str) -> Result<Option<ActiveClaim>, DbError> {
        let mut resp = self
            .client
            .query("SELECT sid, attempt_id, attempt_no, claimed_ms FROM session_active_attempt WHERE sid=$sid;")
            .bind(("sid", sid.to_string()))
            .run().await?;
        let rows: Vec<ActiveClaim> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    // ------------------------------------------------------------------ reads

    pub async fn get_agent_session(&self, sid: &str) -> Result<Option<AgentSessionOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session WHERE sid=$sid;"
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        let rows: Vec<AgentSessionOut> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    pub async fn list_agent_sessions(&self, owner: &str) -> Result<Vec<AgentSessionOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session WHERE owner_principal=$owner \
                 ORDER BY created_ms DESC, sid DESC;"
            ))
            .bind(("owner", owner.to_string()))
            .run()
            .await?;
        let rows: Vec<AgentSessionOut> = resp.take(0)?;
        Ok(rows)
    }

    /// The sessions the account may see now: its own, but not those in a workspace that is
    /// another account's now (E05.5.1.1).
    pub async fn list_held_sessions(&self, owner: &str) -> Result<Vec<AgentSessionOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session WHERE owner_principal=$owner \
                 AND workspace_id NOT IN \
                 (SELECT VALUE meta::id(id) FROM workspace WHERE owner_principal!=$owner) \
                 ORDER BY created_ms DESC, sid DESC;"
            ))
            .bind(("owner", owner.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn list_attempts(&self, sid: &str) -> Result<Vec<AttemptOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt WHERE sid=$sid ORDER BY attempt_no ASC;"
            ))
            .bind(("sid", sid.to_string()))
            .run().await?;
        let rows: Vec<AttemptOut> = resp.take(0)?;
        Ok(rows)
    }

    /// The attempts of many sessions without their transcripts and prompts: what a summary of a
    /// session needs (E05.02).
    pub async fn attempts_light(&self, sids: &[String]) -> Result<Vec<AttemptOut>, DbError> {
        let columns = ATTEMPT_COLS
            // The list shows the beginning of the latest instruction (E05 batch 3.1).
            .replace(" prompt,", " string::slice(prompt, 0, 160) AS prompt,")
            .replace(" output,", " '' AS output,")
            .replace(
                "baseline_json ?? '' AS baseline_json",
                "'' AS baseline_json",
            )
            .replace(
                "evidence_json ?? '' AS evidence_json",
                "'' AS evidence_json",
            );
        let mut resp = self
            .client
            .query(format!(
                "SELECT {columns} FROM execution_attempt WHERE sid IN $sids;"
            ))
            .bind(("sids", sids.to_vec()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn find_attempt_by_request(
        &self,
        sid: &str,
        client_request_id: &str,
    ) -> Result<Option<AttemptOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt \
                 WHERE sid=$sid AND client_request_id=$crid;"
            ))
            .bind(("sid", sid.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .run()
            .await?;
        let rows: Vec<AttemptOut> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    pub async fn get_attempt(&self, attempt_id: &str) -> Result<Option<AttemptOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt WHERE attempt_id=$aid;"
            ))
            .bind(("aid", attempt_id.to_string()))
            .run()
            .await?;
        let rows: Vec<AttemptOut> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    /// Attempts that were let go and have not ended with evidence: what may be on the host. The
    /// phase decides, not `ended_ms`: `UNKNOWN` and `CANCEL_UNVERIFIED` stay in this list until
    /// they are resolved. What waits in the queue is not in it (`waiting`).
    pub async fn list_open_attempts(&self) -> Result<Vec<AttemptOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt \
                 WHERE phase NOT IN [{ENDED_PHASES}, 'QUEUED'];"
            ))
            .run()
            .await?;
        let rows: Vec<AttemptOut> = resp.take(0)?;
        Ok(rows)
    }

    /// Everything the view of one session is made of, read in ONE transaction (R3-04): no write can
    /// come between the session, its attempts and what they hold.
    pub async fn load_view(&self, sid: &str) -> Result<Option<SessionRows>, DbError> {
        use crate::{attention, command_ledger, queue_store};
        let mut resp = self
            .client
            .query(format!(
                "BEGIN TRANSACTION; \
                 SELECT {SESSION_COLS} FROM agent_session WHERE sid=$sid; \
                 SELECT {ATTEMPT_COLS} FROM execution_attempt WHERE sid=$sid ORDER BY attempt_no ASC; \
                 SELECT sid, attempt_id, attempt_no, claimed_ms FROM session_active_attempt \
                   WHERE sid=$sid; \
                 SELECT sid, attempt_id, code, detail, created_ms FROM registry_diagnostic \
                   WHERE sid=$sid ORDER BY created_ms ASC, code ASC; \
                 SELECT {queue} FROM work_queue WHERE hq_session_id=$sid ORDER BY seq ASC; \
                 SELECT {queue} FROM work_queue WHERE state='WAITING' ORDER BY priority DESC, seq ASC; \
                 SELECT {writer} FROM workspace_writer WHERE hq_session_id=$sid; \
                 SELECT {attention} FROM attention_item WHERE hq_session_id=$sid \
                   ORDER BY created_ms ASC; \
                 SELECT {command} FROM command_intent WHERE hq_session_id=$sid \
                   ORDER BY created_ms ASC, seq ASC; \
                 COMMIT TRANSACTION;",
                queue = queue_store::QUEUE_COLS,
                writer = queue_store::WRITER_COLS,
                attention = attention::COLS,
                command = command_ledger::COLS,
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        // Statement 0 is BEGIN.
        let sessions: Vec<AgentSessionOut> = resp.take(1)?;
        let claims: Vec<ActiveClaim> = resp.take(3)?;
        let Some(session) = sessions.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(SessionRows {
            session,
            attempts: resp.take(2)?,
            claim: claims.into_iter().next(),
            diagnostics: resp.take(4)?,
            queue: resp.take(5)?,
            waiting: resp.take(6)?,
            writers: resp.take(7)?,
            attention: resp.take(8)?,
            commands: resp.take(9)?,
        }))
    }

    /// Attempts of any session on this workspace that were open at, or after, `since_ms`.
    pub async fn attempts_in_workspace(
        &self,
        workspace_id: &str,
        since_ms: i64,
    ) -> Result<Vec<AttemptOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt \
                 WHERE sid IN (SELECT VALUE sid FROM agent_session WHERE workspace_id=$wid) \
                   AND (phase NOT IN [{ENDED_PHASES}] OR ended_ms >= $since) \
                 ORDER BY started_ms ASC;"
            ))
            .bind(("wid", workspace_id.to_string()))
            .bind(("since", since_ms))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// Diagnostics the registry recorded for contradictory data of one session.
    pub async fn list_diagnostics(&self, sid: &str) -> Result<Vec<RegistryDiagnostic>, DbError> {
        let mut resp = self
            .client
            .query(
                "SELECT sid, attempt_id, code, detail, created_ms FROM registry_diagnostic \
                 WHERE sid=$sid ORDER BY created_ms ASC, code ASC;",
            )
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        let rows: Vec<RegistryDiagnostic> = resp.take(0)?;
        Ok(rows)
    }

    // ------------------------------------------------------------------ typed updates

    /// Record a dispatch acknowledgement: bind the attempt to the Executor session and instance
    /// that spawned it and show the session as starting, in one transaction. Also used when a lost
    /// ACK is recovered by command id. The binding is set once: an acknowledgement naming another
    /// Executor session or instance is refused (`StaleReport`), a repeated one changes nothing, and
    /// an attempt that has already ended is never touched. The phase only becomes `EXECUTING` when
    /// no process was known before, so a late acknowledgement cannot demote `RUNNING`.
    pub async fn attempt_mark_dispatched(
        &self,
        attempt_id: &str,
        executor_session_id: &str,
        spawn_count: i64,
        ledger_epoch: i64,
        executor_instance_id: &str,
    ) -> Result<(), RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            let from = cur.attempt_phase();
            if from.is_ended() {
                return Ok(());
            }
            if from == AttemptPhase::Queued {
                let why = format!("attempt {attempt_id} was never let go");
                return Err(RegistryError::StaleReport(why).into());
            }
            if !cur.executor_session_id.is_empty() {
                if cur.executor_session_id != executor_session_id {
                    return Err(RegistryError::StaleReport(format!(
                        "attempt {attempt_id} is bound to another Executor session"
                    ))
                    .into());
                }
                if !cur.executor_instance_id.is_empty()
                    && !executor_instance_id.is_empty()
                    && cur.executor_instance_id != executor_instance_id
                {
                    return Err(RegistryError::StaleReport(format!(
                        "attempt {attempt_id} is bound to another Executor instance"
                    ))
                    .into());
                }
                return Ok(());
            }
            let to = if matches!(from, AttemptPhase::Requested | AttemptPhase::Unknown) {
                AttemptPhase::Executing
            } else {
                from
            };
            let vars = agg.session_vars(
                agg.projection_after(attempt_id, to),
                &SessionFacts {
                    obs: Observation::Executor,
                    ..SessionFacts::NONE
                },
            );
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} \
                     UPDATE execution_attempt SET executor_session_id=$esid, phase=$to, \
                       spawn_count=$sc, executor_epoch=$epoch, \
                       executor_instance_id = IF $inst != '' THEN $inst ELSE NONE END \
                       WHERE attempt_id=$aid AND sid=$sid; \
                     UPDATE command_intent SET session_id=$esid, updated_ms=$now, reason='', \
                       executor_instance_id=$inst, state = IF state IN ['DISPATCHED', \
                         'ACKNOWLEDGED', 'UNCERTAIN'] THEN 'APPLIED' ELSE state END \
                       WHERE command_id=$c_id; \
                     COMMIT TRANSACTION;"
                ))
                .bind(vars)
                .bind(("c_id", cur.command_id.clone()))
                .bind(("esid", executor_session_id.to_string()))
                .bind(("to", to.as_str().to_string()))
                .bind(("sc", spawn_count))
                .bind(("epoch", ledger_epoch))
                .bind(("inst", executor_instance_id.to_string()))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// `apply_report` for a phase the Control Plane decided itself (no Executor answer).
    #[allow(clippy::too_many_arguments)]
    pub async fn attempt_update(
        &self,
        attempt_id: &str,
        to: AttemptPhase,
        native_session_id: &str,
        last_seq: i64,
        output: &str,
        output_truncated: bool,
        exit_json: &str,
        report_json: &str,
        evidence: Option<&TerminalEvidence>,
    ) -> Result<(), RegistryError> {
        self.apply_report(&AttemptReport {
            attempt_id,
            to,
            reporter: None,
            basis_rev: None,
            native_session_id,
            model: "",
            last_seq,
            output,
            output_truncated,
            exit_json,
            report_json,
            evidence,
            obs: Observation::Local,
        })
        .await
    }

    /// Whether `r` may speak for this attempt at all (R2B F2).
    fn check_reporter(
        cur: &AttemptHead,
        to: AttemptPhase,
        r: &Reporter<'_>,
    ) -> Result<(), RegistryError> {
        let stale = |why: &str| {
            Err(RegistryError::StaleReport(format!(
                "attempt {}: {why}",
                cur.attempt_id
            )))
        };
        if r.executor_session_id.is_empty() || r.executor_session_id != cur.executor_session_id {
            return stale("report is from another Executor session");
        }
        let bound = cur.executor_instance_id.as_str();
        // Unknown binding (row older than R2B): nothing to compare with, and nothing is guessed.
        if bound.is_empty() || (r.instance_id == bound && r.spawn_instance_id == bound) {
            return Ok(());
        }
        if r.spawn_instance_id != bound {
            return stale("report is about a process of another Executor instance");
        }
        // A successor instance only knows the ledger record of its predecessor: it can say "still
        // there" or "cannot tell", never how the process ended.
        if matches!(to, AttemptPhase::Unknown | AttemptPhase::ReconciledRunning) {
            return Ok(());
        }
        stale("only the Executor instance that spawned the process can report this phase")
    }

    /// Persist one report about one attempt. Attempt, session projection, claim and revision are
    /// written in one transaction, so they can never disagree after a failure.
    ///
    /// * the report must come from the bound Executor session / instance (F2) and, when `basis_rev`
    ///   is given, from a revision nobody has written over since (F10);
    /// * the phase transition is validated; ended phases are sinks and a replay is a no-op;
    /// * an ended phase additionally needs `TerminalEvidence` that matches THIS attempt (R2A F8);
    ///   only then `ended_ms` is set and this attempt's own claim released. Non-terminal phases
    ///   (including UNKNOWN and CANCEL_UNVERIFIED) never release it.
    pub async fn apply_report(&self, r: &AttemptReport<'_>) -> Result<(), RegistryError> {
        let (attempt_id, to) = (r.attempt_id, r.to);
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            if let Some(reporter) = &r.reporter {
                Self::check_reporter(&cur, to, reporter)?;
            }
            let from = cur.attempt_phase();
            if from == to && from.is_ended() {
                // Idempotent replay of an already-ended attempt: nothing to release or rewrite.
                return Ok(());
            }
            if let Some(basis) = r.basis_rev.filter(|b| *b != agg.session.registry_rev) {
                return Err(RegistryError::Conflict(format!(
                    "report is based on revision {basis}, the registry is at {}",
                    agg.session.registry_rev
                )).into());
            }
            // UNKNOWN may become EXECUTING only while no process is known (lost ACK).
            let regress = from == AttemptPhase::Unknown
                && to == AttemptPhase::Executing
                && !cur.executor_session_id.is_empty();
            if !from.can_transition_to(to) || regress {
                return Err(RegistryError::InvalidTransition {
                    entity: "attempt",
                    from: from.to_string(),
                    to: to.to_string(),
                }.into());
            }
            let mut report_json = r.report_json.to_string();
            let never_ran = r.evidence.is_some_and(|e| {
                matches!(
                    e.source,
                    EvidenceSource::DispatchRejected | EvidenceSource::LedgerAbsent
                )
            });
            let command = follow_attempt(CommandState::for_attempt(
                to,
                never_ran,
                cur.executor_session_id.is_empty(),
            ));
            let command_reason = match r.evidence {
                Some(e) => e.reason.clone(),
                None => "NO_ANSWER".to_string(),
            };
            if to.is_ended() {
                let ev = r.evidence.ok_or_else(|| {
                    RegistryError::EvidenceRejected(format!(
                        "{to} for attempt {attempt_id} has no terminal evidence"
                    ))
                })?;
                ev.validate(
                    from,
                    to,
                    &AttemptFacts {
                        command_id: &cur.command_id,
                        executor_session_id: &cur.executor_session_id,
                        executor_instance_id: &cur.executor_instance_id,
                        host_boot_id: &cur.host_boot_id,
                        started_ms: cur.started_ms,
                        now_ms: crate::events::now_ms() as i64,
                    },
                )
                .map_err(RegistryError::EvidenceRejected)?;
                // Why it ended stays traceable next to what the Executor reported.
                let mut kept: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_str(&report_json).unwrap_or_default();
                kept.insert("terminal_evidence".into(), ev.describe());
                report_json = serde_json::Value::Object(kept).to_string();
            }
            let state = agg.projection_after(attempt_id, to);
            let facts = SessionFacts {
                native_session_id: r.native_session_id,
                model: r.model,
                event_cursor: r.last_seq,
                obs: r.obs,
            };
            let vars = agg.session_vars(
                state,
                if state.is_some() {
                    &facts
                } else {
                    &SessionFacts::NONE
                },
            );
            self
                .client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} \
                     UPDATE execution_attempt SET phase=$phase, \
                       native_session_id = IF $native != '' THEN $native ELSE native_session_id END, \
                       last_seq = IF $seq > last_seq THEN $seq ELSE last_seq END, \
                       ended_ms = IF $ended AND ended_ms = 0 THEN $now ELSE ended_ms END, \
                       output = IF $output != '' THEN $output ELSE output END, \
                       output_truncated = IF $output != '' OR $trunc THEN $trunc ELSE output_truncated END, \
                       exit_json = IF $exit != '' THEN $exit ELSE exit_json END, \
                       report_json = IF $report != '' THEN $report ELSE report_json END \
                       WHERE attempt_id=$aid AND sid=$sid; \
                     DELETE session_active_attempt \
                       WHERE $ended = true AND attempt_id=$aid AND sid=$sid; \
                     {RELEASE_WRITER} {command} \
                     COMMIT TRANSACTION;"
                ))
                .bind(vars)
                .bind(("c_id", cur.command_id.clone()))
                .bind(("c_reason", command_reason))
                .bind(("c_result", serde_json::json!({"attempt_phase": to.as_str()}).to_string()))
                .bind(("phase", to.as_str().to_string()))
                .bind(("native", r.native_session_id.to_string()))
                .bind(("seq", r.last_seq))
                .bind(("ended", to.is_ended()))
                .bind(("output", r.output.to_string()))
                .bind(("trunc", r.output_truncated))
                .bind(("exit", r.exit_json.to_string()))
                .bind(("report", report_json))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// Write session-level facts on behalf of `attempt_id`, stating the execution state the caller
    /// believes in. It cannot invent a state: `to` must be reachable in the state machine AND equal
    /// the projection of the attempt the session speaks for, and `attempt_id` must be that attempt.
    /// With `expected_rev` the write is refused as soon as anything newer was written.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_agent_session(
        &self,
        sid: &str,
        attempt_id: &str,
        expected_rev: Option<i64>,
        to: ExecutionState,
        native_session_id: &str,
        model: &str,
        event_cursor: i64,
        obs: Observation,
    ) -> Result<(), RegistryError> {
        let facts = SessionFacts {
            native_session_id,
            model,
            event_cursor,
            obs,
        };
        self.write_session(sid, attempt_id, expected_rev, Some(to), &facts)
            .await
    }

    /// Record a connection observation (connection state / freshness only) for `attempt_id`. The
    /// execution state is not touched.
    pub async fn record_observation(
        &self,
        sid: &str,
        attempt_id: &str,
        expected_rev: Option<i64>,
        obs: Observation,
    ) -> Result<(), RegistryError> {
        let facts = SessionFacts {
            obs,
            ..SessionFacts::NONE
        };
        self.write_session(sid, attempt_id, expected_rev, None, &facts)
            .await
    }

    async fn write_session(
        &self,
        sid: &str,
        attempt_id: &str,
        expected_rev: Option<i64>,
        to: Option<ExecutionState>,
        facts: &SessionFacts<'_>,
    ) -> Result<(), RegistryError> {
        retrying(|| async {
            let agg = self
                .load_aggregate(sid)
                .await?
                .ok_or_else(|| RegistryError::NotFound(sid.to_string()))?;
            let rev = agg.session.registry_rev;
            if let Some(basis) = expected_rev.filter(|b| *b != rev) {
                return Err(RegistryError::Conflict(format!(
                    "session {sid} is at revision {rev}, not {basis}"
                ))
                .into());
            }
            let from = agg.session.execution_state();
            let cur = agg.current().filter(|c| c.attempt_id == attempt_id);
            if let Some(to) = to {
                let invalid = || RegistryError::InvalidTransition {
                    entity: "session",
                    from: from.to_string(),
                    to: to.to_string(),
                };
                if !from.can_transition_to(to) {
                    return Err(invalid().into());
                }
                if to.is_settled() {
                    if let Some(open) = agg
                        .attempts
                        .iter()
                        .find(|a| a.attempt_phase().is_unresolved())
                    {
                        return Err(RegistryError::Unresolved(format!(
                            "session {sid} cannot become {to}: attempt {} is {}",
                            open.attempt_id, open.phase
                        ))
                        .into());
                    }
                }
                if cur.is_some_and(|c| {
                    let phase = c.attempt_phase();
                    let fresh = to == ExecutionState::Created && phase == AttemptPhase::Requested;
                    ExecutionState::for_phase(phase) != to && !fresh
                }) {
                    return Err(invalid().into());
                }
            }
            if cur.is_none() {
                return Err(RegistryError::StaleReport(format!(
                    "attempt {attempt_id} is not the current attempt of session {sid}"
                ))
                .into());
            }
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} COMMIT TRANSACTION;"
                ))
                .bind(agg.session_vars(to, facts))
                .run()
                .await?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_state::ATTEMPT_PHASES;

    /// SQL and Rust must agree on what "ended" means, or claims are released wrongly.
    #[test]
    fn ended_phases_in_sql_are_the_ended_phases_of_the_state_machine() {
        let ended: Vec<String> = ATTEMPT_PHASES
            .iter()
            .filter(|p| p.is_ended())
            .map(|p| format!("'{p}'"))
            .collect();
        assert_eq!(ENDED_PHASES, ended.join(", "));
    }
}
