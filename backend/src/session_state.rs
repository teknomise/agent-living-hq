//! E04.01 typed session registry states (pure, no I/O).
//!
//! The blueprint keeps three things apart and so does the registry:
//!   * execution state — what the HQ session / attempt is doing (this file: `ExecutionState`,
//!     `AttemptPhase`);
//!   * connection state — whether HQ can currently observe the runtime (`ConnectionState`);
//!   * freshness — how old the last observation is (`Freshness`, derived at read time, never
//!     stored, so there is no per-sample write).
//!
//! The wire/DB strings are the ones E03 already stored (`created`, `starting`, … and
//! `REQUESTED`, `EXECUTING`, …) so E03 rows stay readable without conversion.

use std::fmt;

/// Session-level execution state (`agent_session.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Created,
    /// Accepted and waiting for its turn (E04.03). Nothing was sent.
    Queued,
    Starting,
    Running,
    Completed,
    Failed,
    Cancelled,
    /// Cancellation was requested but process-tree cleanup could not be proven.
    CancelUnverified,
    /// HQ cannot prove what the runtime is doing. Never treated as finished.
    Unknown,
}

pub const EXECUTION_STATES: [ExecutionState; 9] = [
    ExecutionState::Created,
    ExecutionState::Queued,
    ExecutionState::Starting,
    ExecutionState::Running,
    ExecutionState::Completed,
    ExecutionState::Failed,
    ExecutionState::Cancelled,
    ExecutionState::CancelUnverified,
    ExecutionState::Unknown,
];

impl ExecutionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::CancelUnverified => "cancel_unverified",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        EXECUTION_STATES.iter().copied().find(|v| v.as_str() == s)
    }

    /// The attempt that produced this state has ended with evidence (a follow-up may start a
    /// new attempt). `CancelUnverified` and `Unknown` are NOT settled: the runtime may still be
    /// alive, so the session stays blocked until the attempt is resolved with evidence (R2A F1).
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Execution state a session shows for an attempt phase (E03 `status_for_phase`).
    pub fn for_phase(phase: AttemptPhase) -> Self {
        match phase {
            AttemptPhase::Queued => Self::Queued,
            AttemptPhase::Requested | AttemptPhase::Executing => Self::Starting,
            AttemptPhase::Running | AttemptPhase::ReconciledRunning => Self::Running,
            AttemptPhase::Completed => Self::Completed,
            AttemptPhase::Failed => Self::Failed,
            AttemptPhase::Cancelled => Self::Cancelled,
            AttemptPhase::CancelUnverified => Self::CancelUnverified,
            AttemptPhase::Unknown => Self::Unknown,
        }
    }

    /// Valid session transitions. Same-state writes are always allowed (idempotent refresh).
    ///
    /// * nothing ever returns to `created`;
    /// * `created` / live states (`starting`, `running`, `unknown`) may move forward to any other
    ///   state (the watcher may first observe a later phase than the dispatcher wrote);
    /// * `running` never goes back to `starting` (R2B F3);
    /// * settled states only leave through a new attempt (`queued` or `starting`); the registry
    ///   performs that move only inside `open_attempt`;
    /// * `queued` is let go (`starting`) or cancelled; only a new attempt leads there (E04.03; the
    ///   registry itself puts back what was let go and never sent);
    /// * `cancel_unverified` is unresolved: it never leaves through a new attempt, only to
    ///   `cancelled` once cleanup is verified with evidence.
    pub fn can_transition_to(self, to: Self) -> bool {
        if self == to {
            return true;
        }
        if to == Self::Created {
            return false;
        }
        match self {
            Self::Completed | Self::Failed | Self::Cancelled => {
                matches!(to, Self::Starting | Self::Queued)
            }
            _ if to == Self::Queued => false,
            Self::Queued => matches!(to, Self::Starting | Self::Cancelled),
            Self::Running => to != Self::Starting,
            Self::Created | Self::Starting | Self::Unknown => true,
            Self::CancelUnverified => to == Self::Cancelled,
        }
    }
}

impl fmt::Display for ExecutionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Attempt-level phase (`execution_attempt.phase`). Values are the Executor's own phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptPhase {
    /// Waiting for its turn (E04.03): it holds nothing on the host and was not sent.
    Queued,
    Requested,
    Executing,
    Running,
    ReconciledRunning,
    Unknown,
    Completed,
    Failed,
    Cancelled,
    CancelUnverified,
}

pub const ATTEMPT_PHASES: [AttemptPhase; 10] = [
    AttemptPhase::Queued,
    AttemptPhase::Requested,
    AttemptPhase::Executing,
    AttemptPhase::Running,
    AttemptPhase::ReconciledRunning,
    AttemptPhase::Unknown,
    AttemptPhase::Completed,
    AttemptPhase::Failed,
    AttemptPhase::Cancelled,
    AttemptPhase::CancelUnverified,
];

impl AttemptPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Requested => "REQUESTED",
            Self::Executing => "EXECUTING",
            Self::Running => "RUNNING",
            Self::ReconciledRunning => "RECONCILED_RUNNING",
            Self::Unknown => "UNKNOWN",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
            Self::Cancelled => "CANCELLED",
            Self::CancelUnverified => "CANCEL_UNVERIFIED",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        ATTEMPT_PHASES.iter().copied().find(|v| v.as_str() == s)
    }

    /// Phase an Executor report maps to. An unrecognised phase is `Unknown`, never guessed.
    pub fn from_executor(s: &str) -> Self {
        Self::parse(s).unwrap_or(Self::Unknown)
    }

    /// The attempt has ended with evidence (`ended_ms` is set, the active-attempt claim is
    /// released). `CancelUnverified` and `Unknown` are NOT ended: the process may still be alive
    /// (R2A F1; E03 treated `CancelUnverified` as ended, which let a follow-up spawn a second
    /// runtime next to a possibly surviving one).
    pub fn is_ended(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Not ended: the attempt keeps the session's active claim.
    pub fn is_unresolved(self) -> bool {
        !self.is_ended()
    }

    /// `requested` is initial only; `running` / `reconciled_running` never go back to `executing`
    /// (R2B F3: a late dispatch acknowledgement); otherwise the observation phases
    /// (executing/running/reconciled/unknown) move among themselves, and into any ended phase,
    /// which additionally needs `TerminalEvidence`; ended phases are sinks; an unverified
    /// cancellation can only be resolved to `cancelled`. Same-phase writes are idempotent.
    ///
    /// No report moves an attempt into or out of `queued`: it is let go, put back or cancelled by
    /// `admit_queued`, `requeue_unsent` and `cancel_queued` alone, which also write what goes with it.
    pub fn can_transition_to(self, to: Self) -> bool {
        if self == to {
            return true;
        }
        if to == Self::Requested || to == Self::Queued {
            return false;
        }
        match self {
            Self::Queued => false,
            Self::Running | Self::ReconciledRunning => to != Self::Executing,
            Self::Requested | Self::Executing | Self::Unknown => true,
            Self::Completed | Self::Failed | Self::Cancelled => false,
            Self::CancelUnverified => to == Self::Cancelled,
        }
    }
}

impl fmt::Display for AttemptPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether HQ can currently observe the runtime. Independent of execution state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// No runtime process is expected (not yet dispatched, or the attempt ended).
    None,
    /// The Executor answered the last query for the live attempt.
    Connected,
    /// The Executor could not be queried for a live attempt.
    Unreachable,
    /// Never observed (new, or migrated E03 row).
    Unknown,
}

impl ConnectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Connected => "connected",
            Self::Unreachable => "unreachable",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::None,
            Self::Connected,
            Self::Unreachable,
            Self::Unknown,
        ]
        .into_iter()
        .find(|v| v.as_str() == s)
    }
}

/// Age of the last observation. Derived on read; the registry stores only `last_observed_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Fresh,
    Stale,
    /// Live session that has never been observed.
    Unknown,
    /// Session has ended or has no runtime; observation age is irrelevant.
    Final,
}

/// A live session observed within this window is `fresh` (the watcher polls every 400 ms).
pub const FRESH_WINDOW_MS: i64 = 15_000;

impl Freshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Stale => "stale",
            Self::Unknown => "unknown",
            Self::Final => "final",
        }
    }

    pub fn derive(state: ExecutionState, last_observed_ms: i64, now_ms: i64) -> Self {
        if state.is_settled() || matches!(state, ExecutionState::Created | ExecutionState::Queued) {
            return Self::Final;
        }
        if last_observed_ms <= 0 {
            return Self::Unknown;
        }
        if now_ms.saturating_sub(last_observed_ms) <= FRESH_WINDOW_MS {
            Self::Fresh
        } else {
            Self::Stale
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Terminal evidence (R2A F8)
// ---------------------------------------------------------------------------------------------

/// An unrecorded dispatch is only called "never ran" after the Executor ledger has been silent
/// for this long (an in-flight spawn gets that window).
pub const LEDGER_ABSENT_GRACE_MS: i64 = 30_000;

/// Dispatch refusals that are issued before any process can have been created (Control Plane
/// authorisation, Executor request validation). Every other error code — ledger errors, IPC
/// errors, a lost ACK — is ambiguous: the process may exist, so the attempt stays `UNKNOWN` and is
/// resolved only by Executor evidence (or by the ledger-absence window).
pub const NEVER_SPAWNED_CODES: [&str; 11] = [
    "FORBIDDEN",
    "REVOKED",
    "INVALID_REQUEST",
    NOT_SPAWNED,
    COMMAND_VOID,
    LEDGER_CHANGED,
    RUNTIME_BUSY,
    EXECUTOR_CLOSING,
    CAPACITY_INSUFFICIENT,
    POLICY_CHANGED,
    LIMIT_NOT_APPLIED,
];

/// Refusals that will pass (E0403-R1). Each is given by the Executor before it records or starts
/// anything, so the instruction goes back to the queue instead of failing. All are about the host or
/// the Executor, never about one instruction.
pub const TRANSIENT_REFUSALS: [&str; 5] = [
    RUNTIME_BUSY,
    EXECUTOR_CLOSING,
    CAPACITY_INSUFFICIENT,
    POLICY_CHANGED,
    LEDGER_CHANGED,
];

/// The host has no room for it; `reason` says of what (E04.05).
pub const CAPACITY_INSUFFICIENT: &str = "CAPACITY_INSUFFICIENT";

/// The reservation was cut from a policy that is not in force any more.
pub const POLICY_CHANGED: &str = "POLICY_CHANGED";

/// The limits that go with the reservation could not be put in place, so the program was not started.
pub const LIMIT_NOT_APPLIED: &str = "LIMIT_NOT_APPLIED";

/// Another native execution is not proven ended; the instruction was refused before it was recorded.
pub const RUNTIME_BUSY: &str = "RUNTIME_BUSY";

/// The Executor is being stopped and starts nothing any more.
pub const EXECUTOR_CLOSING: &str = "EXECUTOR_CLOSING";

/// The Executor refused a command whose id had been closed: it never ran (E04.06).
pub const COMMAND_VOID: &str = "COMMAND_VOID";

/// The Executor's ledger is not the one the command was bound to; it was refused. This is proof only
/// because the Control Plane sends a spawn once: no earlier delivery can have run (E04.06).
pub const LEDGER_CHANGED: &str = "LEDGER_CHANGED";

/// The Executor's own proof that the operating system refused to create the process. It is kept in
/// its ledger, so it also settles an attempt whose refusal answer was lost.
pub const NOT_SPAWNED: &str = "NOT_SPAWNED";

/// Where terminal evidence comes from. Only these four sources can end an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceSource {
    /// The Executor refused the spawn with a definite error code: no process was created.
    DispatchRejected,
    /// The Executor ledger has no record of the command (authoritative `NOT_FOUND`) and the
    /// dispatch was never acknowledged: no process was created.
    LedgerAbsent,
    /// The Executor reports the execution ended on its own, with a verified-clean cleanup report
    /// (every transport, R4). An exit alone says nothing about the tools the runtime started.
    ExecutorExit,
    /// The Executor's cancellation report proves the whole boundary is empty.
    ExecutorCancel,
    /// E04.09: the host has booted again since this attempt was spawned: nothing of it can be
    /// alive. It says that the execution ended, never how the work went.
    HostRebooted,
}

impl EvidenceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DispatchRejected => "dispatch_rejected",
            Self::LedgerAbsent => "ledger_absent",
            Self::ExecutorExit => "executor_exit",
            Self::ExecutorCancel => "executor_cancel",
            Self::HostRebooted => "host_rebooted",
        }
    }
}

/// What the registry knows about the attempt the evidence claims to finish.
pub struct AttemptFacts<'a> {
    pub command_id: &'a str,
    pub executor_session_id: &'a str,
    /// Executor instance bound at dispatch (empty = unknown: E03 / R2A row).
    pub executor_instance_id: &'a str,
    /// The boot of the host it was spawned in (empty = not known).
    pub host_boot_id: &'a str,
    pub started_ms: i64,
    pub now_ms: i64,
}

/// Proof offered to end an attempt. The registry (not the HTTP route) validates it against the
/// attempt row, so a stale or foreign report cannot release another attempt's claim.
#[derive(Debug, Clone)]
pub struct TerminalEvidence {
    pub source: EvidenceSource,
    /// Command id the evidence was produced for.
    pub command_id: String,
    /// Executor session the evidence was produced by (empty for "never ran" evidence).
    pub executor_session_id: String,
    /// Executor instance that produced the evidence (empty = not reported).
    pub executor_instance_id: String,
    /// Machine-readable reason (error code / observation), kept for traceability.
    pub reason: String,
    /// Executor `direct_exit` object, when reported.
    pub exit: Option<serde_json::Value>,
    /// Executor cancellation / cleanup `report` object, when reported.
    pub report: Option<serde_json::Value>,
}

impl TerminalEvidence {
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "source": self.source.as_str(),
            "reason": self.reason,
            "command_id": self.command_id,
            "executor_session_id": self.executor_session_id,
            "executor_instance_id": self.executor_instance_id,
        })
    }

    /// Whether a report proves every process of the execution boundary is gone.
    pub fn report_is_verified_clean(report: &serde_json::Value) -> Result<(), String> {
        let flag = |k: &str| report.get(k).and_then(|v| v.as_bool());
        let empty_list = |k: &str| {
            report
                .get(k)
                .and_then(|v| v.as_array())
                .map(|a| a.is_empty())
        };
        if report.get("status").and_then(|v| v.as_str()) != Some("VerifiedCleanWithinSession") {
            return Err("report status is not VerifiedCleanWithinSession".into());
        }
        if flag("direct_child_reaped") != Some(true) {
            return Err("direct child not proven reaped".into());
        }
        if flag("session_empty") != Some(true) {
            return Err("session not proven empty".into());
        }
        if flag("io_end_observed") != Some(true) || flag("io_workers_joined") != Some(true) {
            return Err("io end not proven".into());
        }
        if flag("subtree_verified") != Some(true) {
            return Err("processes below the Executor not proven gone".into());
        }
        if empty_list("unattributed") != Some(true) {
            return Err("unattributed processes reported or not reported".into());
        }
        if empty_list("escaped") != Some(true) {
            return Err("escaped processes reported or not reported".into());
        }
        if empty_list("zombies") != Some(true) {
            return Err("zombies reported or not reported".into());
        }
        Ok(())
    }

    /// Check that this evidence is allowed to move an attempt `from` -> `to`.
    pub fn validate(
        &self,
        from: AttemptPhase,
        to: AttemptPhase,
        a: &AttemptFacts<'_>,
    ) -> Result<(), String> {
        if !to.is_ended() {
            return Err(format!("{to} is not a terminal phase"));
        }
        if self.command_id.is_empty() || self.command_id != a.command_id {
            return Err("evidence belongs to a different command".into());
        }
        if self.reason.trim().is_empty() {
            return Err("evidence has no reason".into());
        }
        let same_executor_session = || {
            !self.executor_session_id.is_empty()
                && self.executor_session_id == a.executor_session_id
        };
        // R2B F2: once an attempt is bound to an Executor instance, only that instance reaped the
        // process and can prove its end. A binding that is unknown (older row) is not guessed.
        let same_instance = || {
            a.executor_instance_id.is_empty() || self.executor_instance_id == a.executor_instance_id
        };
        match self.source {
            EvidenceSource::DispatchRejected | EvidenceSource::LedgerAbsent => {
                if to != AttemptPhase::Failed {
                    return Err("a never-ran attempt can only be FAILED".into());
                }
                // If HQ ever recorded an Executor session the process may exist.
                if !a.executor_session_id.is_empty() {
                    return Err("attempt has an Executor session; it may have run".into());
                }
                if self.source == EvidenceSource::DispatchRejected {
                    let recorded = self.reason == NOT_SPAWNED && from == AttemptPhase::Unknown;
                    if from != AttemptPhase::Requested && !recorded {
                        return Err("a rejected dispatch must come from REQUESTED".into());
                    }
                    if !NEVER_SPAWNED_CODES.contains(&self.reason.as_str()) {
                        return Err(format!(
                            "refusal code {} does not prove the process was never created",
                            self.reason
                        ));
                    }
                } else {
                    if !matches!(from, AttemptPhase::Requested | AttemptPhase::Unknown) {
                        return Err("ledger absence only resolves REQUESTED/UNKNOWN".into());
                    }
                    if a.now_ms.saturating_sub(a.started_ms) < LEDGER_ABSENT_GRACE_MS {
                        return Err("ledger absence not yet conclusive (grace window)".into());
                    }
                }
                Ok(())
            }
            EvidenceSource::ExecutorExit => {
                if !matches!(to, AttemptPhase::Completed | AttemptPhase::Failed) {
                    return Err("an Executor exit can only be COMPLETED or FAILED".into());
                }
                if from == AttemptPhase::CancelUnverified {
                    return Err(
                        "an unverified cancellation resolves only via cancel evidence".into(),
                    );
                }
                if !same_executor_session() {
                    return Err("evidence is from a different Executor session".into());
                }
                if !same_instance() {
                    return Err("evidence is from a different Executor instance".into());
                }
                let report =
                    self.report.as_ref().filter(|r| r.is_object()).ok_or(
                        "an exit without a cleanup report does not prove its tools stopped",
                    )?;
                Self::report_is_verified_clean(report)?;
                // The runtime of a server transport is ended by HQ after it reported its result;
                // everywhere else the result is the exit itself.
                let reported =
                    report.get("ended_by").and_then(|v| v.as_str()) == Some("native_outcome");
                let success = self
                    .exit
                    .as_ref()
                    .and_then(|e| e.get("success"))
                    .and_then(|v| v.as_bool())
                    .ok_or("exit has no success flag")?;
                if to == AttemptPhase::Completed && !success && !reported {
                    return Err("COMPLETED needs a successful exit".into());
                }
                Ok(())
            }
            EvidenceSource::HostRebooted => {
                // A stop that was asked for and never proven ends as what was asked.
                let ends_as = if from == AttemptPhase::CancelUnverified {
                    AttemptPhase::Cancelled
                } else {
                    AttemptPhase::Failed
                };
                if to != ends_as {
                    return Err(format!(
                        "an execution cut off by a reboot ends as {ends_as:?}"
                    ));
                }
                if !same_executor_session() {
                    return Err("evidence is from a different Executor session".into());
                }
                let now = self
                    .report
                    .as_ref()
                    .and_then(|r| r["host_boot_id"].as_str());
                match now {
                    Some(now) if !now.is_empty() && !a.host_boot_id.is_empty() => {
                        if now == a.host_boot_id {
                            return Err("the host has not booted again".into());
                        }
                        Ok(())
                    }
                    _ => Err("the boot of this execution or of the host is not known".into()),
                }
            }
            EvidenceSource::ExecutorCancel => {
                if to != AttemptPhase::Cancelled {
                    return Err("cancel evidence can only produce CANCELLED".into());
                }
                if !same_executor_session() {
                    return Err("evidence is from a different Executor session".into());
                }
                if !same_instance() {
                    return Err("evidence is from a different Executor instance".into());
                }
                let report = self
                    .report
                    .as_ref()
                    .filter(|r| r.is_object())
                    .ok_or("cancel evidence has no report")?;
                Self::report_is_verified_clean(report)
            }
        }
    }
}

/// Registry write failures that callers must tell apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// The requested state change is not in the state machine.
    InvalidTransition {
        entity: &'static str,
        from: String,
        to: String,
    },
    /// An optimistic update lost to a concurrent writer (safe to re-read and retry).
    Conflict(String),
    /// The record does not exist.
    NotFound(String),
    /// Terminal evidence was missing or did not prove the claimed outcome (R2A F8).
    EvidenceRejected(String),
    /// A new attempt was refused because an earlier attempt is unresolved (R2A F1).
    Unresolved(String),
    /// The report belongs to an attempt / Executor instance that is not the bound one (R2B F2, F3).
    StaleReport(String),
    /// The data violates a database constraint (unique index, assertion, type).
    Constraint(String),
    /// The database gave up on the statement after its own time limit.
    Timeout(String),
    /// The database is unreachable or did not answer; whether a write took effect is unknown.
    Unavailable(String),
    /// Any other database / driver failure.
    Db(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTransition { entity, from, to } => {
                write!(f, "invalid {entity} transition {from} -> {to}")
            }
            Self::Conflict(m) => write!(f, "registry conflict: {m}"),
            Self::NotFound(m) => write!(f, "registry record not found: {m}"),
            Self::EvidenceRejected(m) => write!(f, "terminal evidence rejected: {m}"),
            Self::Unresolved(m) => write!(f, "unresolved attempt: {m}"),
            Self::StaleReport(m) => write!(f, "stale report rejected: {m}"),
            Self::Constraint(m) => write!(f, "registry constraint violated: {m}"),
            Self::Timeout(m) => write!(f, "registry timeout: {m}"),
            Self::Unavailable(m) => write!(f, "registry unavailable: {m}"),
            Self::Db(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for RegistryError {}

impl From<RegistryError> for String {
    fn from(e: RegistryError) -> String {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_round_trip_and_match_e03_values() {
        for s in EXECUTION_STATES {
            assert_eq!(ExecutionState::parse(s.as_str()), Some(s));
        }
        for p in ATTEMPT_PHASES {
            assert_eq!(AttemptPhase::parse(p.as_str()), Some(p));
        }
        // Exact E03 wire strings (compatibility with stored rows).
        assert_eq!(
            ExecutionState::CancelUnverified.as_str(),
            "cancel_unverified"
        );
        assert_eq!(
            AttemptPhase::ReconciledRunning.as_str(),
            "RECONCILED_RUNNING"
        );
        assert_eq!(ExecutionState::parse("bogus"), None);
        assert_eq!(AttemptPhase::parse("running"), None);
        assert_eq!(
            AttemptPhase::from_executor("Escaped"),
            AttemptPhase::Unknown
        );
    }

    #[test]
    fn session_nothing_returns_to_created() {
        for s in EXECUTION_STATES {
            if s != ExecutionState::Created {
                assert!(!s.can_transition_to(ExecutionState::Created), "{s}");
            }
        }
        assert!(ExecutionState::Created.can_transition_to(ExecutionState::Created));
    }

    #[test]
    fn session_settled_states_only_leave_through_a_new_attempt() {
        use ExecutionState::*;
        for from in [Completed, Failed, Cancelled] {
            for to in EXECUTION_STATES {
                let ok = to == from || to == Starting || to == Queued;
                assert_eq!(from.can_transition_to(to), ok, "{from} -> {to}");
            }
        }
        assert!(!Completed.can_transition_to(Failed));
        assert!(!Cancelled.can_transition_to(Completed));
        assert!(!Failed.can_transition_to(Unknown));
        assert!(!Completed.can_transition_to(Running));
        // R2A F1: an unverified cancellation is NOT settled; a new attempt can never follow it.
        assert!(CancelUnverified.can_transition_to(Cancelled));
        assert!(!CancelUnverified.can_transition_to(Starting));
        assert!(!CancelUnverified.can_transition_to(Completed));
        assert!(!CancelUnverified.can_transition_to(Failed));
        assert!(!CancelUnverified.can_transition_to(Unknown));
        assert!(!CancelUnverified.can_transition_to(Running));
        assert!(!CancelUnverified.is_settled());
        assert!(!Unknown.is_settled());
    }

    #[test]
    fn session_live_states_reach_every_later_state() {
        use ExecutionState::*;
        for from in [Created, Starting, Running, Unknown] {
            for to in EXECUTION_STATES {
                // R2B F3: running -> starting is a regression, not a forward move.
                let ok = (to != Created || from == Created)
                    && to != Queued
                    && (from, to) != (Running, Starting);
                assert_eq!(from.can_transition_to(to), ok, "{from} -> {to}");
            }
        }
    }

    #[test]
    fn attempt_ended_phases_are_sinks() {
        use AttemptPhase::*;
        for from in [Completed, Failed, Cancelled] {
            for to in ATTEMPT_PHASES {
                assert_eq!(from.can_transition_to(to), to == from, "{from} -> {to}");
            }
        }
        assert!(CancelUnverified.can_transition_to(Cancelled));
        assert!(!CancelUnverified.can_transition_to(Running));
        assert!(!CancelUnverified.can_transition_to(Completed));
        assert!(!CancelUnverified.can_transition_to(Unknown));
    }

    #[test]
    fn cancel_unverified_and_unknown_are_unresolved_not_ended() {
        // R2A F1: only COMPLETED / FAILED / CANCELLED end an attempt.
        for p in ATTEMPT_PHASES {
            let ended = matches!(
                p,
                AttemptPhase::Completed | AttemptPhase::Failed | AttemptPhase::Cancelled
            );
            assert_eq!(p.is_ended(), ended, "{p}");
            assert_eq!(p.is_unresolved(), !ended, "{p}");
        }
    }

    fn facts<'a>() -> AttemptFacts<'a> {
        AttemptFacts {
            command_id: "cmd-1",
            executor_session_id: "esid-1",
            executor_instance_id: "exi-1",
            host_boot_id: "",
            started_ms: 0,
            now_ms: 100_000,
        }
    }
    fn clean_report() -> serde_json::Value {
        serde_json::json!({"status":"VerifiedCleanWithinSession","direct_child_reaped":true,"session_empty":true,
            "io_end_observed":true,"io_workers_joined":true,"subtree_verified":true,"unattributed":[],"escaped":[],"zombies":[]})
    }
    fn ev(source: EvidenceSource) -> TerminalEvidence {
        TerminalEvidence {
            source,
            command_id: "cmd-1".into(),
            executor_session_id: "esid-1".into(),
            executor_instance_id: "exi-1".into(),
            reason: "r".into(),
            exit: Some(serde_json::json!({"success":true,"code":0})),
            report: (source == EvidenceSource::ExecutorExit).then(clean_report),
        }
    }

    #[test]
    fn evidence_matrix_accepts_only_matching_proof() {
        use AttemptPhase::*;
        // ended by itself
        assert!(ev(EvidenceSource::ExecutorExit)
            .validate(Running, Completed, &facts())
            .is_ok());
        // successful exit required for COMPLETED, any exit for FAILED
        let mut failed_exit = ev(EvidenceSource::ExecutorExit);
        failed_exit.exit = Some(serde_json::json!({"success":false,"code":1}));
        assert!(failed_exit.validate(Running, Completed, &facts()).is_err());
        assert!(failed_exit.validate(Running, Failed, &facts()).is_ok());
        // missing exit and report
        let mut none = ev(EvidenceSource::ExecutorExit);
        none.exit = None;
        assert!(none.validate(Unknown, Completed, &facts()).is_err());
        assert!(none.validate(Unknown, Failed, &facts()).is_err());
        // another command / another executor session
        let mut other = ev(EvidenceSource::ExecutorExit);
        other.command_id = "cmd-0".into();
        assert!(other.validate(Running, Completed, &facts()).is_err());
        let mut other = ev(EvidenceSource::ExecutorExit);
        other.executor_session_id = "esid-0".into();
        assert!(other.validate(Running, Completed, &facts()).is_err());
        // an unresolved report (descendants may survive) never ends the attempt
        let mut dirty = ev(EvidenceSource::ExecutorExit);
        dirty.report = Some(serde_json::json!({"status":"EscapeDetected","escaped":[7]}));
        assert!(dirty.validate(Running, Failed, &facts()).is_err());
        // an unverified cancellation is resolved only by cancel evidence
        assert!(ev(EvidenceSource::ExecutorExit)
            .validate(CancelUnverified, Completed, &facts())
            .is_err());
        // cancel evidence: whole boundary proven empty
        let mut c = ev(EvidenceSource::ExecutorCancel);
        c.report = Some(clean_report());
        assert!(c.validate(CancelUnverified, Cancelled, &facts()).is_ok());
        assert!(c.validate(Unknown, Cancelled, &facts()).is_ok());
        assert!(c.validate(Running, Completed, &facts()).is_err());
        for key in [
            "direct_child_reaped",
            "session_empty",
            "subtree_verified",
            "io_end_observed",
            "io_workers_joined",
        ] {
            let mut r = clean_report();
            r[key] = serde_json::json!(false);
            let mut bad = ev(EvidenceSource::ExecutorCancel);
            bad.report = Some(r);
            assert!(
                bad.validate(CancelUnverified, Cancelled, &facts()).is_err(),
                "{key}"
            );
        }
        let mut r = clean_report();
        r["escaped"] = serde_json::json!([42]);
        let mut bad = ev(EvidenceSource::ExecutorCancel);
        bad.report = Some(r);
        assert!(bad.validate(CancelUnverified, Cancelled, &facts()).is_err());
        let mut no_report = ev(EvidenceSource::ExecutorCancel);
        no_report.report = None;
        assert!(no_report
            .validate(CancelUnverified, Cancelled, &facts())
            .is_err());
        // empty reason is not traceable
        let mut quiet = ev(EvidenceSource::ExecutorExit);
        quiet.reason = " ".into();
        assert!(quiet.validate(Running, Completed, &facts()).is_err());
    }

    /// R4 T10: an exit code is about one process; it never ends an attempt on its own, and a report
    /// that leaves any question open does not either.
    #[test]
    fn an_exit_without_proof_that_everything_stopped_ends_nothing() {
        use AttemptPhase::*;
        for (to, success) in [(Completed, true), (Failed, false), (Failed, true)] {
            let with = |report: Option<serde_json::Value>| {
                let mut e = ev(EvidenceSource::ExecutorExit);
                e.exit = Some(serde_json::json!({"success": success, "code": 0}));
                e.report = report;
                e.validate(Running, to, &facts())
            };
            assert!(with(None).is_err(), "{to}: exit alone");
            assert!(with(Some(serde_json::Value::Null)).is_err(), "{to}");
            assert!(with(Some(clean_report())).is_ok(), "{to}");
            for (key, value) in [
                ("subtree_verified", serde_json::json!(false)),
                ("subtree_verified", serde_json::Value::Null),
                ("unattributed", serde_json::json!([7])),
                ("unattributed", serde_json::Value::Null),
                ("escaped", serde_json::json!([7])),
                ("status", serde_json::json!("CleanupIncomplete")),
            ] {
                let mut r = clean_report();
                r[key] = value.clone();
                assert!(with(Some(r)).is_err(), "{to}: {key}={value}");
            }
        }
        // A server is ended by HQ after it reported success; its own exit is then a signal.
        let mut server = ev(EvidenceSource::ExecutorExit);
        server.exit = Some(serde_json::json!({"success": false, "signal": "SIGTERM"}));
        assert!(server.validate(Running, Completed, &facts()).is_err());
        let mut r = clean_report();
        r["ended_by"] = serde_json::json!("native_outcome");
        server.report = Some(r);
        assert!(server.validate(Running, Completed, &facts()).is_ok());
    }

    /// R4 T13: only the Executor's own record that nothing was created also settles an attempt
    /// whose refusal was lost (UNKNOWN), and never one that has an Executor session.
    #[test]
    fn a_recorded_non_spawn_settles_a_lost_refusal() {
        use AttemptPhase::*;
        let refusal = |reason: &str| TerminalEvidence {
            executor_session_id: String::new(),
            exit: None,
            report: None,
            reason: reason.into(),
            ..ev(EvidenceSource::DispatchRejected)
        };
        let never = AttemptFacts {
            executor_session_id: "",
            executor_instance_id: "",
            ..facts()
        };
        for from in [Requested, Unknown] {
            assert!(refusal(NOT_SPAWNED).validate(from, Failed, &never).is_ok());
            assert!(refusal(NOT_SPAWNED)
                .validate(from, Failed, &facts())
                .is_err());
            assert!(refusal("SPAWN_FAILED")
                .validate(from, Failed, &never)
                .is_err());
        }
        assert!(refusal(NOT_SPAWNED)
            .validate(CancelUnverified, Failed, &never)
            .is_err());
    }

    #[test]
    fn evidence_must_come_from_the_bound_executor_instance() {
        use AttemptPhase::*;
        for source in [EvidenceSource::ExecutorExit, EvidenceSource::ExecutorCancel] {
            let to = if source == EvidenceSource::ExecutorCancel {
                Cancelled
            } else {
                Completed
            };
            for (instance, ok) in [("exi-1", true), ("exi-2", false), ("", false)] {
                let mut e = ev(source);
                e.report = Some(clean_report());
                e.executor_instance_id = instance.into();
                assert_eq!(e.validate(Running, to, &facts()).is_ok(), ok, "{instance}");
                // an attempt whose instance is unknown (older row) keeps the R2A rules
                let legacy = AttemptFacts {
                    executor_instance_id: "",
                    ..facts()
                };
                assert!(e.validate(Running, to, &legacy).is_ok());
            }
        }
    }

    #[test]
    fn only_another_boot_of_the_host_ends_an_attempt() {
        use AttemptPhase::*;
        let rebooted = |now: &str| TerminalEvidence {
            report: Some(serde_json::json!({"host_boot_id": now})),
            ..ev(EvidenceSource::HostRebooted)
        };
        let booted = AttemptFacts {
            host_boot_id: "boot-1",
            ..facts()
        };
        for from in [Running, Unknown] {
            assert!(rebooted("boot-2").validate(from, Failed, &booted).is_ok());
        }
        let stopped = rebooted("boot-2");
        assert!(stopped
            .validate(CancelUnverified, Cancelled, &booted)
            .is_ok());
        assert!(stopped.validate(CancelUnverified, Failed, &booted).is_err());
        assert!(rebooted("boot-1")
            .validate(Unknown, Failed, &booted)
            .is_err());
        assert!(rebooted("").validate(Unknown, Failed, &booted).is_err());
        assert!(rebooted("boot-2")
            .validate(Unknown, Completed, &booted)
            .is_err());
        // An attempt whose boot was never recorded is not judged by it.
        assert!(rebooted("boot-2")
            .validate(Unknown, Failed, &facts())
            .is_err());
    }

    #[test]
    fn running_never_goes_back_to_executing() {
        use AttemptPhase::*;
        assert!(!Running.can_transition_to(Executing));
        assert!(!ReconciledRunning.can_transition_to(Executing));
        assert!(Running.can_transition_to(ReconciledRunning));
        assert!(Executing.can_transition_to(Running));
    }

    #[test]
    fn never_ran_evidence_requires_no_executor_session_and_a_grace_window() {
        use AttemptPhase::*;
        let never = |source| TerminalEvidence {
            source,
            command_id: "cmd-1".into(),
            executor_session_id: String::new(),
            executor_instance_id: String::new(),
            reason: "FORBIDDEN".into(),
            exit: None,
            report: None,
        };
        let no_session = AttemptFacts {
            command_id: "cmd-1",
            executor_session_id: "",
            executor_instance_id: "",
            host_boot_id: "",
            started_ms: 0,
            now_ms: 100_000,
        };
        assert!(never(EvidenceSource::DispatchRejected)
            .validate(Requested, Failed, &no_session)
            .is_ok());
        assert!(never(EvidenceSource::DispatchRejected)
            .validate(Requested, Completed, &no_session)
            .is_err());
        assert!(never(EvidenceSource::DispatchRejected)
            .validate(Unknown, Failed, &no_session)
            .is_err());
        for ambiguous in [
            "ACK_LOST",
            "LEDGER_ERROR",
            "EXECUTOR_ERROR",
            "IDEMPOTENCY_CONFLICT",
        ] {
            let mut lost = never(EvidenceSource::DispatchRejected);
            lost.reason = ambiguous.into();
            assert!(
                lost.validate(Requested, Failed, &no_session).is_err(),
                "{ambiguous}"
            );
        }
        // an attempt that has an Executor session may have run
        assert!(never(EvidenceSource::DispatchRejected)
            .validate(Requested, Failed, &facts())
            .is_err());
        assert!(never(EvidenceSource::LedgerAbsent)
            .validate(Unknown, Failed, &facts())
            .is_err());
        // ledger absence: only after the grace window
        assert!(never(EvidenceSource::LedgerAbsent)
            .validate(Unknown, Failed, &no_session)
            .is_ok());
        let young = AttemptFacts {
            command_id: "cmd-1",
            executor_session_id: "",
            executor_instance_id: "",
            host_boot_id: "",
            started_ms: 90_000,
            now_ms: 100_000,
        };
        assert!(never(EvidenceSource::LedgerAbsent)
            .validate(Unknown, Failed, &young)
            .is_err());
        assert!(never(EvidenceSource::LedgerAbsent)
            .validate(Running, Failed, &no_session)
            .is_err());
    }

    #[test]
    fn attempt_requested_is_initial_only() {
        use AttemptPhase::*;
        for from in ATTEMPT_PHASES {
            if from != Requested {
                assert!(!from.can_transition_to(Requested), "{from}");
            }
        }
        for to in ATTEMPT_PHASES {
            assert_eq!(Requested.can_transition_to(to), to != Queued, "{to}");
        }
    }

    /// E04.03: a report about a runtime cannot be about work that still waits.
    #[test]
    fn no_report_moves_an_attempt_into_or_out_of_the_queue() {
        for p in ATTEMPT_PHASES
            .iter()
            .filter(|p| **p != AttemptPhase::Queued)
        {
            assert!(!AttemptPhase::Queued.can_transition_to(*p), "{p}");
            assert!(!p.can_transition_to(AttemptPhase::Queued), "{p}");
        }
        assert!(AttemptPhase::Queued.is_unresolved());
        for to in EXECUTION_STATES {
            use ExecutionState::*;
            let ok = matches!(to, Queued | Starting | Cancelled);
            assert_eq!(Queued.can_transition_to(to), ok, "{to}");
        }
    }

    #[test]
    fn unknown_is_not_ended_and_never_settles_a_session() {
        assert!(!AttemptPhase::Unknown.is_ended());
        assert!(!ExecutionState::Unknown.is_settled());
        assert_eq!(
            ExecutionState::for_phase(AttemptPhase::Unknown),
            ExecutionState::Unknown
        );
        // Observation phases move among themselves, but never to an ended phase by themselves
        // being "ended".
        assert!(AttemptPhase::Unknown.can_transition_to(AttemptPhase::Running));
        assert!(AttemptPhase::Running.can_transition_to(AttemptPhase::Unknown));
    }

    #[test]
    fn phase_to_state_mapping_matches_e03() {
        use AttemptPhase as P;
        use ExecutionState as S;
        assert_eq!(S::for_phase(P::Queued), S::Queued);
        assert_eq!(S::for_phase(P::Requested), S::Starting);
        assert_eq!(S::for_phase(P::Executing), S::Starting);
        assert_eq!(S::for_phase(P::Running), S::Running);
        assert_eq!(S::for_phase(P::ReconciledRunning), S::Running);
        assert_eq!(S::for_phase(P::Completed), S::Completed);
        assert_eq!(S::for_phase(P::Failed), S::Failed);
        assert_eq!(S::for_phase(P::Cancelled), S::Cancelled);
        assert_eq!(S::for_phase(P::CancelUnverified), S::CancelUnverified);
    }

    #[test]
    fn freshness_is_derived_not_stored() {
        use ExecutionState::*;
        let now = 1_000_000;
        assert_eq!(
            Freshness::derive(Running, now - 1_000, now),
            Freshness::Fresh
        );
        assert_eq!(
            Freshness::derive(Running, now - FRESH_WINDOW_MS - 1, now),
            Freshness::Stale
        );
        assert_eq!(Freshness::derive(Running, 0, now), Freshness::Unknown);
        assert_eq!(Freshness::derive(Unknown, 0, now), Freshness::Unknown);
        assert_eq!(Freshness::derive(Completed, 0, now), Freshness::Final);
        assert_eq!(Freshness::derive(Created, 0, now), Freshness::Final);
        assert_eq!(Freshness::derive(Queued, 0, now), Freshness::Final);
    }

    #[test]
    fn connection_strings_round_trip() {
        for c in [
            ConnectionState::None,
            ConnectionState::Connected,
            ConnectionState::Unreachable,
            ConnectionState::Unknown,
        ] {
            assert_eq!(ConnectionState::parse(c.as_str()), Some(c));
        }
    }
}
