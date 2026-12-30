//! What the Control Plane knows about its Executor and, from that, what it can say about a runtime
//! (E04.02). Pure: no I/O, and nothing here decides an outcome. The registry's `ExecutionState` /
//! `AttemptPhase` stay the only state machine; everything below is a view derived from it and from
//! the last observation, and may be lost without harm.
//!
//! Three questions are kept apart:
//!   * does the Executor answer? (`Link`)
//!   * is the runtime alive? (`alive` / `stopped` / `unverifiable`)
//!   * has the attempt ended? (only the registry, with evidence)
//!
//! A lost connection answers the first with "no", the second with "unverifiable", and says nothing
//! about the third.

use crate::resources::Report;
use crate::session_state::AttemptPhase;
use serde_json::{json, Value};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Not asked yet.
    Unknown,
    /// It answered the last question.
    Responsive,
    /// It accepts connections and does not answer in time.
    Unresponsive,
    /// There is nobody to talk to.
    Disconnected,
}

impl Link {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Responsive => "responsive",
            Self::Unresponsive => "unresponsive",
            Self::Disconnected => "disconnected",
        }
    }

    /// Reason code for an attempt that cannot be observed because of this.
    pub fn disturbance(self) -> &'static str {
        match self {
            Self::Unresponsive => "EXECUTOR_UNRESPONSIVE",
            _ => "EXECUTOR_DISCONNECTED",
        }
    }
}

/// The Executor as last seen. In memory only: a heartbeat is never a database write.
#[derive(Debug, Clone)]
pub struct ExecutorSeen {
    pub link: Link,
    /// Since when `link` has this value.
    pub since_ms: u64,
    pub last_heartbeat_ms: u64,
    /// The same moment on a clock that cannot be set back; `last_heartbeat_ms` is for showing.
    pub answered_at: Option<Instant>,
    pub failures: u32,
    pub reason: String,
    pub instance_id: String,
    pub previous_instance_id: String,
    pub replaced_ms: u64,
    /// The Executor's own account of its means.
    pub containment: Value,
    pub runtime: Value,
    /// Native executions it allows at a time. Kept when it is replaced, until the next one says.
    pub slots: Slots,
    /// Its last account of resources, and when it came.
    pub resources: Option<(Instant, std::sync::Arc<Report>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slots {
    Limited(usize),
    /// Only an Executor for tests with harmless runtimes says so.
    Unlimited,
}

impl Default for ExecutorSeen {
    fn default() -> Self {
        Self {
            link: Link::Unknown,
            since_ms: 0,
            last_heartbeat_ms: 0,
            answered_at: None,
            failures: 0,
            reason: String::new(),
            instance_id: String::new(),
            previous_instance_id: String::new(),
            replaced_ms: 0,
            containment: Value::Null,
            runtime: Value::Null,
            slots: Slots::Limited(1),
            resources: None,
        }
    }
}

impl ExecutorSeen {
    fn enter(&mut self, link: Link, now: u64) -> bool {
        let changed = self.link != link;
        if changed {
            self.link = link;
            self.since_ms = now;
        }
        changed
    }

    /// An answer to anything is a heartbeat. True when something changed that people care about.
    pub fn answered(&mut self, answer: &Value, now: u64) -> bool {
        self.last_heartbeat_ms = now;
        self.answered_at = Some(Instant::now());
        self.failures = 0;
        self.reason.clear();
        if answer["containment"].is_object() {
            self.containment = answer["containment"].clone();
        }
        // The version is asked after the start: an answer without one says nothing.
        if answer["opencode"]["version"].is_string() || self.runtime.is_null() {
            self.runtime = answer["opencode"].clone();
        }
        if let Some(limited) = answer["slots"]["limited"].as_bool() {
            self.slots = match answer["slots"]["count"].as_u64() {
                _ if !limited => Slots::Unlimited,
                Some(n) => Slots::Limited(n as usize),
                None => Slots::Limited(1),
            };
        }
        if answer["resources"].is_object() {
            let read = serde_json::from_value(answer["resources"].clone()).ok();
            self.resources = read.map(|r| (Instant::now(), std::sync::Arc::new(r)));
        }
        let id = answer["executor_instance_id"].as_str().unwrap_or("");
        let replaced = !id.is_empty() && !self.instance_id.is_empty() && id != self.instance_id;
        if replaced {
            self.previous_instance_id = std::mem::take(&mut self.instance_id);
            self.replaced_ms = now;
            self.runtime = answer["opencode"].clone();
            if !answer["containment"].is_object() {
                self.containment = Value::Null; // that was about the earlier one
            }
        }
        if !id.is_empty() {
            self.instance_id = id.to_string();
        }
        self.enter(Link::Responsive, now) || replaced
    }

    /// `asked`: when the question was put that got no answer. If anything was answered since, this
    /// says nothing any more.
    pub fn failed(&mut self, link: Link, reason: &str, asked: Instant, now: u64) -> bool {
        if self.answered_at.is_some_and(|t| t > asked) {
            return false;
        }
        self.failures = self.failures.saturating_add(1);
        self.reason = reason.to_string();
        self.enter(link, now)
    }

    pub fn view(&self) -> Value {
        let known = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let time = |t: u64| (t > 0).then_some(t);
        json!({
            "state": self.link.as_str(),
            "since_ms": time(self.since_ms),
            "last_heartbeat_ms": time(self.last_heartbeat_ms),
            "failures": self.failures,
            "reason": known(&self.reason),
            "instance_id": known(&self.instance_id),
            "previous_instance_id": known(&self.previous_instance_id),
            "replaced_ms": time(self.replaced_ms),
        })
    }

    pub fn containment_view(&self) -> Value {
        if self.containment.is_object() {
            self.containment.clone()
        } else {
            // Not told, so nothing is promised.
            json!({"level": "UNVERIFIED", "missing": ["NOT_REPORTED"]})
        }
    }
}

/// Waiting time before the next try after `errors` failures in a row: quick at first, then slower,
/// never faster again and never giving up (a process may be running). A returning Executor ends the
/// wait early.
pub fn retry_pause_ms(errors: u32) -> u64 {
    match errors {
        0 => 400,
        1..=4 => 400u64 << (errors - 1),
        5..=150 => 5_000,
        _ => 10_000,
    }
}

/// What is known about the attempt a session speaks for.
pub struct Facts<'a> {
    pub phase: AttemptPhase,
    pub executor_session_id: &'a str,
    pub bound_instance_id: &'a str,
    pub native_known: bool,
    pub report: &'a Value,
    pub exit: &'a Value,
    /// Stored disturbance: `{code, detail, since_ms, cleared_ms}` or null.
    pub disturbance: &'a Value,
    /// Last `runtime` object of the Executor about this attempt, or null.
    pub observed: &'a Value,
    pub pending_permissions: usize,
    /// The session is blocked for another reason (claim, contradictory history).
    pub blocked: bool,
}

/// Why an attempt ended the way it did, from what was reported; `None` = nothing went wrong.
pub fn end_reason(f: &Facts<'_>) -> Option<(&'static str, String)> {
    let by = f.report["ended_by"].as_str().unwrap_or("");
    match f.phase {
        AttemptPhase::Cancelled if by == "executor_shutdown" => {
            Some(("EXECUTOR_SHUTDOWN", "the Executor was stopped".into()))
        }
        AttemptPhase::Failed => {
            if let Some(code) = f.exit["error_code"].as_str() {
                return Some(("NEVER_STARTED", code.to_string()));
            }
            if f.executor_session_id.is_empty() {
                return Some((
                    "NEVER_STARTED",
                    "the instruction never reached a runtime".into(),
                ));
            }
            // Only the kernel's own count is evidence of that, never the signal alone.
            let killed = f.report["resources"]["oom_kills"].as_u64().unwrap_or(0) > 0;
            if killed && f.exit["signal"].is_string() {
                let limit = f.report["resources"]["limits"]["memory_bytes"].as_u64();
                let detail = limit.map_or(String::new(), |l| format!("{} MiB", l >> 20));
                return Some(("RUNTIME_OUT_OF_MEMORY", detail));
            }
            if by == "native_outcome" {
                return Some(("RUNTIME_REPORTED_FAILURE", String::new()));
            }
            if let Some(signal) = f.exit["signal"].as_str() {
                return Some(("RUNTIME_CRASHED", signal.to_string()));
            }
            Some(match f.exit["code"].as_i64() {
                Some(0) => ("RUNTIME_ENDED_EARLY", "exit code 0 without a result".into()),
                Some(code) => ("RUNTIME_CRASHED", format!("exit code {code}")),
                None => ("RUNTIME_ENDED_EARLY", "exit unknown".into()),
            })
        }
        _ => None,
    }
}

/// The `lifecycle` object of the API.
pub fn lifecycle(f: &Facts<'_>, executor: &ExecutorSeen, freshness: &str) -> Value {
    let ended = f.phase.is_ended();
    let started = !f.executor_session_id.is_empty();
    let reachable = executor.link == Link::Responsive;
    let replaced = !f.bound_instance_id.is_empty()
        && !executor.instance_id.is_empty()
        && f.bound_instance_id != executor.instance_id;
    let observed = f.observed["state"].as_str();
    let state = match f.phase {
        _ if ended && !started => "not_started",
        _ if ended => "ended",
        AttemptPhase::Unknown
        | AttemptPhase::CancelUnverified
        | AttemptPhase::ReconciledRunning => match observed {
            Some(s @ ("stopping" | "force_stopping" | "verifying_stop")) if reachable => s,
            _ => "unverified",
        },
        AttemptPhase::Queued => "queued",
        AttemptPhase::Requested => "initializing",
        AttemptPhase::Executing => observed.unwrap_or("starting"),
        _ => observed.unwrap_or("running"),
    };
    let alive = if ended {
        if started {
            "stopped"
        } else {
            "not_started"
        }
    } else if !started && matches!(f.phase, AttemptPhase::Queued | AttemptPhase::Requested) {
        "not_started"
    } else if !reachable {
        "unverifiable"
    } else {
        f.observed["alive"].as_str().unwrap_or("unverifiable")
    };
    let termination = match f.phase {
        AttemptPhase::CancelUnverified => "unverified",
        AttemptPhase::Unknown if f.report.is_object() => "unverified",
        _ if ended && started => "verified",
        _ if ["stopping", "force_stopping", "verifying_stop"].contains(&state) => "in_progress",
        _ => "not_requested",
    };
    let active = |d: &Value| d["code"].is_string() && d["cleared_ms"].is_null();
    let failure = match end_reason(f) {
        Some((code, detail)) => json!({"code": code, "detail": detail}),
        None if !ended && active(f.disturbance) => json!({
            "code": f.disturbance["code"],
            "detail": f.disturbance["detail"],
            "since_ms": f.disturbance["since_ms"],
        }),
        None => Value::Null,
    };
    let can = |why: Option<&str>| json!({"available": why.is_none(), "reason": why});
    let executor_gone = (!reachable).then(|| executor.link.disturbance());
    let stop = if ended {
        Some("ALREADY_ENDED")
    } else if !started {
        Some("NOT_STARTED")
    } else if termination == "in_progress" {
        Some("STOP_IN_PROGRESS")
    } else if replaced {
        Some("RUNTIME_NOT_OWNED")
    } else {
        executor_gone
    };
    let message = if !ended {
        Some("NOT_ENDED")
    } else if f.blocked {
        Some("SESSION_BLOCKED")
    } else if !f.native_known {
        Some("NATIVE_SESSION_UNKNOWN")
    } else {
        executor_gone
    };
    let answer = if ended || f.pending_permissions == 0 {
        Some("NOTHING_ASKED")
    } else if replaced {
        Some("RUNTIME_NOT_OWNED")
    } else {
        executor_gone
    };
    let mut seen = executor.view();
    seen["replaced_since_start"] = json!(replaced);
    json!({
        "runtime_state": state,
        "runtime_liveness": alive,
        "survivors": f.observed["survivors"],
        "executor": seen,
        "freshness": freshness,
        "termination": {
            "state": termination,
            "forced": f.report["forced"],
            "ended_by": f.report["ended_by"],
        },
        "containment": executor.containment_view(),
        "failure": failure,
        "actions": {
            "stop": can(stop),
            "cancel_queue": can((f.phase != AttemptPhase::Queued).then_some("NOT_QUEUED")),
            "send_message": can(message),
            "answer_permission": can(answer),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(link: Link) -> ExecutorSeen {
        ExecutorSeen {
            link,
            instance_id: "exi-a".into(),
            ..Default::default()
        }
    }

    const NOTHING: Value = Value::Null;

    fn facts(phase: AttemptPhase) -> Facts<'static> {
        Facts {
            phase,
            executor_session_id: "exec-1",
            bound_instance_id: "exi-a",
            native_known: true,
            report: &NOTHING,
            exit: &NOTHING,
            disturbance: &NOTHING,
            observed: &NOTHING,
            pending_permissions: 0,
            blocked: false,
        }
    }

    #[test]
    fn answers_and_failures_move_the_link_and_nothing_else() {
        let mut e = ExecutorSeen::default();
        assert!(e.answered(&json!({"executor_instance_id": "exi-a"}), 100));
        assert!(!e.answered(&json!({"executor_instance_id": "exi-a"}), 200));
        assert_eq!(
            (e.link, e.since_ms, e.last_heartbeat_ms),
            (Link::Responsive, 100, 200)
        );
        assert!(e.failed(Link::Unresponsive, "late", Instant::now(), 300));
        assert!(!e.failed(Link::Unresponsive, "late", Instant::now(), 400));
        assert_eq!((e.failures, e.since_ms, e.last_heartbeat_ms), (2, 300, 200));
        assert!(e.failed(Link::Disconnected, "gone", Instant::now(), 500));
        assert!(e.answered(&json!({"executor_instance_id": "exi-b"}), 600));
        assert_eq!((e.failures, e.replaced_ms), (0, 600));
        assert_eq!(
            (e.instance_id.as_str(), e.previous_instance_id.as_str()),
            ("exi-b", "exi-a")
        );
    }

    /// Also when the wall clock was set back in between.
    #[test]
    fn a_question_put_before_the_last_answer_proves_no_failure() {
        let mut e = ExecutorSeen::default();
        let asked = Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(2));
        e.answered(&json!({"executor_instance_id": "exi-a"}), 9_000_000);
        assert!(!e.failed(Link::Unresponsive, "late", asked, 100));
        assert_eq!((e.link, e.failures), (Link::Responsive, 0));
        assert!(e.failed(Link::Unresponsive, "late", Instant::now(), 100));
    }

    #[test]
    fn a_replacement_is_noticed_even_without_an_interruption() {
        let mut e = ExecutorSeen::default();
        e.answered(
            &json!({"executor_instance_id": "exi-a", "containment": {"level": "DEGRADED"}}),
            1,
        );
        assert_eq!(e.containment_view()["level"], "DEGRADED");
        assert!(e.answered(&json!({"executor_instance_id": "exi-b"}), 2));
        assert_eq!(e.containment_view()["level"], "UNVERIFIED", "not inherited");
    }

    #[test]
    fn retries_slow_down_and_never_stop() {
        let pauses: Vec<u64> = (0..200).map(retry_pause_ms).collect();
        assert!(pauses[1..].windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(
            (pauses[1], pauses[4], pauses[5], pauses[199]),
            (400, 3_200, 5_000, 10_000)
        );
        assert_eq!(retry_pause_ms(u32::MAX), 10_000);
    }

    /// A lost connection is not an end, and it takes away what cannot be done without it.
    #[test]
    fn without_the_executor_a_runtime_is_unverifiable_not_ended() {
        for link in [Link::Unresponsive, Link::Disconnected, Link::Unknown] {
            let mut f = facts(AttemptPhase::Running);
            let last = json!({"state": "running", "alive": "alive"});
            f.observed = &last;
            let v = lifecycle(&f, &seen(link), "stale");
            assert_eq!(v["runtime_liveness"], "unverifiable");
            assert_ne!(v["runtime_state"], "ended");
            assert_eq!(v["actions"]["stop"]["available"], false);
            assert_eq!(v["actions"]["send_message"]["available"], false);
        }
    }

    #[test]
    fn a_runtime_of_an_earlier_executor_is_not_offered_for_control() {
        let mut f = facts(AttemptPhase::ReconciledRunning);
        f.bound_instance_id = "exi-old";
        f.pending_permissions = 1;
        let v = lifecycle(&f, &seen(Link::Responsive), "fresh");
        assert_eq!(v["runtime_state"], "unverified");
        assert_eq!(v["actions"]["stop"]["reason"], "RUNTIME_NOT_OWNED");
        assert_eq!(
            v["actions"]["answer_permission"]["reason"],
            "RUNTIME_NOT_OWNED"
        );
    }

    #[test]
    fn an_unproven_end_is_never_shown_as_verified() {
        let report = json!({"status": "EscapeDetected"});
        for phase in [AttemptPhase::Unknown, AttemptPhase::CancelUnverified] {
            let mut f = facts(phase);
            f.report = &report;
            let v = lifecycle(&f, &seen(Link::Responsive), "fresh");
            assert_eq!(v["termination"]["state"], "unverified", "{phase}");
            assert_eq!(v["runtime_state"], "unverified");
            assert_eq!(v["actions"]["send_message"]["available"], false);
            assert_eq!(v["actions"]["stop"]["available"], true);
        }
    }

    /// SIGKILL alone may come from anywhere.
    #[test]
    fn out_of_memory_is_only_said_with_the_kernels_count() {
        let exit = json!({"signal": "Killed", "code": null});
        let code = |resources: Value| {
            let report = json!({"ended_by": "runtime_exit", "resources": resources});
            let mut f = facts(AttemptPhase::Failed);
            f.executor_session_id = "e";
            (f.report, f.exit) = (&report, &exit);
            end_reason(&f).unwrap()
        };
        for no in [
            json!(null),
            json!({"oom_kills": null}),
            json!({"oom_kills": 0}),
        ] {
            assert_eq!(code(no).0, "RUNTIME_CRASHED");
        }
        let yes = json!({"oom_kills": 1, "limits": {"memory_bytes": 64 << 20}});
        assert_eq!(code(yes), ("RUNTIME_OUT_OF_MEMORY", "64 MiB".into()));
    }

    #[test]
    fn a_crash_a_reported_failure_and_a_refusal_are_told_apart() {
        let code = |by: &str, exit: Value, sid: &'static str| {
            let report = json!({"ended_by": by});
            let mut f = facts(AttemptPhase::Failed);
            f.executor_session_id = sid;
            (f.report, f.exit) = (&report, &exit);
            end_reason(&f).unwrap().0
        };
        let killed = json!({"signal": "Killed", "code": null});
        assert_eq!(code("runtime_exit", killed.clone(), "e"), "RUNTIME_CRASHED");
        assert_eq!(
            code("runtime_exit", json!({"code": 3}), "e"),
            "RUNTIME_CRASHED"
        );
        assert_eq!(
            code("runtime_exit", json!({"code": 0}), "e"),
            "RUNTIME_ENDED_EARLY"
        );
        // Its server was ended by the Executor afterwards; that is no crash.
        assert_eq!(
            code("native_outcome", killed, "e"),
            "RUNTIME_REPORTED_FAILURE"
        );
        assert_eq!(
            code("", json!({"error_code": "NOT_SPAWNED"}), ""),
            "NEVER_STARTED"
        );
        assert!(end_reason(&facts(AttemptPhase::Completed)).is_none());
    }
}
