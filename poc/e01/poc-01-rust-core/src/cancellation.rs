use crate::pidfd::SignalError;
use crate::procfs::{self, ProcInfo};
use crate::session::{DirectExit, OwnedSession};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    Running,
    TerminatingGrace,
    TerminatingForce,
    Verifying,
    Terminal(TerminalStatus),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalStatus {
    VerifiedCleanWithinSession,
    EscapeDetected,
    CleanupIncomplete,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancellationReport {
    pub direct_child_reaped: bool,
    pub session_empty: bool,
    pub io_end_observed: bool,
    pub io_workers_joined: bool,
    pub status: TerminalStatus,
    pub direct_exit: Option<DirectExit>,
    pub failure_detail: Option<String>,
    pub escaped: Vec<u32>,
    pub zombies: Vec<u32>,
    pub elapsed: Duration,
}

const FORCE_BOUND: Duration = Duration::from_secs(5);
const REAP_BOUND: Duration = Duration::from_secs(5);
const VERIFY_BOUND: Duration = Duration::from_secs(5);

fn escaped_pids(session: &OwnedSession) -> Vec<u32> {
    let mut escaped = Vec::new();
    for known in session.known_descendants() {
        if let Ok(Some(current)) = procfs::read_stat_optional(known.pid) {
            if current.starttime == known.starttime && current.session != session.sid {
                escaped.push(current.pid);
            }
        }
    }
    escaped
}

fn build_report(
    session: &OwnedSession,
    direct_exit: Option<DirectExit>,
    session_empty: bool,
    zombies: Vec<u32>,
    io_end_observed: bool,
    io_workers_joined: bool,
    hard_fail: &Option<String>,
    elapsed: Duration,
) -> CancellationReport {
    let escaped = escaped_pids(session);
    let direct_child_reaped = direct_exit.is_some();
    let status = if hard_fail.is_some() {
        TerminalStatus::Failed
    } else if !escaped.is_empty() {
        TerminalStatus::EscapeDetected
    } else if direct_child_reaped && session_empty && io_end_observed && io_workers_joined {
        TerminalStatus::VerifiedCleanWithinSession
    } else {
        TerminalStatus::CleanupIncomplete
    };
    CancellationReport {
        direct_child_reaped,
        session_empty,
        io_end_observed,
        io_workers_joined,
        status,
        direct_exit,
        failure_detail: hard_fail.clone(),
        escaped,
        zombies,
        elapsed,
    }
}

impl OwnedSession {
    /// Non-destructive IO finish: waits (bounded by `io_timeout`) for
    /// natural EOF. Resumable after external events (e.g. an escapee
    /// finally terminating). Results are cached on the session.
    pub async fn finish_io(&mut self) -> (bool, bool) {
        let timeout = self.io_timeout;
        let (eof, joined) = match self.transport {
            crate::session::Transport::Tokio => match self.tokio_io_mut() {
                Some(io) => io.finish(timeout).await,
                None => (true, true),
            },
            crate::session::Transport::Pty => match self.pty_io_mut() {
                Some(io) => io.finish(timeout).await,
                None => (true, true),
            },
        };
        self.io_end_cached = eof;
        self.io_joined_cached = joined;
        (eof, joined)
    }

    /// Destructive IO stop: terminate/abort workers and join them.
    pub async fn stop_io(&mut self) -> (bool, bool) {
        let (eof, joined) = match self.transport {
            crate::session::Transport::Tokio => match self.tokio_io_mut() {
                Some(io) => io.stop().await,
                None => (true, true),
            },
            crate::session::Transport::Pty => match self.pty_io_mut() {
                Some(io) => io.stop(),
                None => (true, true),
            },
        };
        self.io_end_cached = eof;
        self.io_joined_cached = joined;
        (eof, joined)
    }

    /// Recompute the terminal report from current observable state
    /// (used after an escapee is terminated externally and IO is
    /// finished). Direct-exit status is taken from the last report when
    /// the handle can no longer be polled.
    pub fn refresh_outcome(&mut self) -> CancellationReport {
        let previous = self.last_report.clone();
        let direct_exit = match self.try_wait_direct() {
            Ok(Some(exit)) => Some(exit),
            _ => previous.as_ref().and_then(|r| r.direct_exit.clone()),
        };
        let (session_empty, zombies) = match self.census() {
            Ok(members) => {
                let zombies: Vec<u32> = members
                    .iter()
                    .filter(|m| m.is_zombie())
                    .map(|m| m.pid)
                    .collect();
                let empty = !members.iter().any(|m| m.is_active());
                (empty, zombies)
            }
            Err(_) => (false, Vec::new()),
        };
        let report = build_report(
            self,
            direct_exit,
            session_empty,
            zombies,
            self.io_end_cached,
            self.io_joined_cached,
            &self.hard_fail.clone(),
            previous
                .as_ref()
                .map(|r| r.elapsed)
                .unwrap_or(Duration::ZERO),
        );
        self.state = LifecycleState::Terminal(report.status);
        self.last_report = Some(report.clone());
        report
    }
}

fn note_signal_result(
    result: Result<(), SignalError>,
    signalled: &mut HashSet<u32>,
    pid: u32,
    hard_fail: &mut Option<String>,
) {
    match result {
        Ok(()) => {}
        Err(SignalError::AlreadyGone) => {}
        Err(SignalError::IdentityMismatch { .. }) => {
            // Identity changed underfoot (exit+possible reuse or session
            // escape): this snapshot entry is not signalled; the next
            // census re-evaluates from fresh /proc evidence.
            signalled.remove(&pid);
        }
        Err(SignalError::CapabilityUnavailable(err)) => {
            *hard_fail = Some(format!("pidfd capability unavailable for pid {pid}: {err}"));
        }
        Err(err) => {
            *hard_fail = Some(format!("signal pid {pid}: {err}"));
        }
    }
}

/// Cancellation state machine:
/// Running → TerminatingGrace → TerminatingForce (if needed) →
/// Verifying → terminal status. Signals are delivered per verified
/// process via pidfd; no numeric-PID fallback exists anywhere here.
/// Idempotent: calls after a terminal VerifiedClean/Failed outcome
/// return the recorded report without sending further signals.
pub async fn cancel_tree(session: &mut OwnedSession, grace: Duration) -> CancellationReport {
    if let Some(prev) = &session.last_report {
        if matches!(
            prev.status,
            TerminalStatus::VerifiedCleanWithinSession | TerminalStatus::Failed
        ) {
            return prev.clone();
        }
    }
    let started = std::time::Instant::now();
    session.state = LifecycleState::TerminatingGrace;
    let mut hard_fail: Option<String> = None;
    let mut direct_exit: Option<DirectExit> = None;
    let mut term_signalled: HashSet<u32> = HashSet::new();

    // --- Grace phase: SIGTERM every active session member (verified
    // per-process via pidfd), including members discovered by later
    // censuses (spawned during grace). ---
    let grace_deadline = started + grace;
    'grace: loop {
        if direct_exit.is_none() {
            match session.try_wait_direct() {
                Ok(Some(exit)) => direct_exit = Some(exit),
                Ok(None) => {}
                Err(err) => {
                    hard_fail = Some(format!("direct try_wait during grace: {err}"));
                    break 'grace;
                }
            }
        }
        match session.census() {
            Ok(members) => {
                let active: Vec<ProcInfo> = members.into_iter().filter(|m| m.is_active()).collect();
                if active.is_empty() && direct_exit.is_some() {
                    break 'grace;
                }
                for member in &active {
                    if term_signalled.insert(member.pid) {
                        let result = session.signal_member(member, libc::SIGTERM);
                        note_signal_result(result, &mut term_signalled, member.pid, &mut hard_fail);
                        if hard_fail.is_some() {
                            break 'grace;
                        }
                    }
                }
                if active.is_empty() {
                    break 'grace;
                }
            }
            Err(err) => {
                hard_fail = Some(format!("census during grace: {err}"));
                break 'grace;
            }
        }
        if std::time::Instant::now() >= grace_deadline {
            break 'grace;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // --- Force phase, only if the grace phase did not finish the job. ---
    if hard_fail.is_none() {
        let remaining = match session.census() {
            Ok(members) => members.iter().any(|m| m.is_active()) || direct_exit.is_none(),
            Err(err) => {
                hard_fail = Some(format!("census before force: {err}"));
                false
            }
        };
        if remaining {
            session.state = LifecycleState::TerminatingForce;
            let force_deadline = std::time::Instant::now() + FORCE_BOUND;
            let mut kill_signalled: HashSet<u32> = HashSet::new();
            'force: loop {
                if direct_exit.is_none() {
                    match session.try_wait_direct() {
                        Ok(Some(exit)) => direct_exit = Some(exit),
                        Ok(None) => {}
                        Err(err) => {
                            hard_fail = Some(format!("direct try_wait during force: {err}"));
                            break 'force;
                        }
                    }
                }
                match session.census() {
                    Ok(members) => {
                        let active: Vec<ProcInfo> =
                            members.into_iter().filter(|m| m.is_active()).collect();
                        if active.is_empty() && direct_exit.is_some() {
                            break 'force;
                        }
                        for member in &active {
                            if kill_signalled.insert(member.pid) {
                                let result =
                                    session.signal_member(member, libc::SIGKILL);
                                note_signal_result(
                                    result,
                                    &mut kill_signalled,
                                    member.pid,
                                    &mut hard_fail,
                                );
                                if hard_fail.is_some() {
                                    break 'force;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        hard_fail = Some(format!("census during force: {err}"));
                        break 'force;
                    }
                }
                if std::time::Instant::now() >= force_deadline {
                    hard_fail = Some("force termination bound exceeded".to_string());
                    break 'force;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }

    // --- Reap direct child (bounded poll of the owned handle). ---
    // Attempted even when an earlier phase failed, so the report can
    // always distinguish "direct reaped" from the original failure.
    if direct_exit.is_none() {
        let deadline = std::time::Instant::now() + REAP_BOUND;
        loop {
            match session.try_wait_direct() {
                Ok(Some(exit)) => {
                    direct_exit = Some(exit);
                    break;
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        if hard_fail.is_none() {
                            hard_fail = Some("direct reap bound exceeded".to_string());
                        }
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(err) => {
                    if hard_fail.is_none() {
                        hard_fail = Some(format!("direct reap: {err}"));
                    }
                    break;
                }
            }
        }
    }

    session.state = LifecycleState::Verifying;
    // Session emptiness: bounded census poll; zombies are recorded
    // separately and do not count as active members.
    let mut session_empty = false;
    let mut zombies: Vec<u32> = Vec::new();
    {
        let deadline = std::time::Instant::now() + VERIFY_BOUND;
        loop {
            match session.census() {
                Ok(members) => {
                    zombies = members
                        .iter()
                        .filter(|m| m.is_zombie())
                        .map(|m| m.pid)
                        .collect();
                    if !members.iter().any(|m| m.is_active()) {
                        session_empty = true;
                        break;
                    }
                }
                Err(err) => {
                    if hard_fail.is_none() {
                        hard_fail = Some(format!("census during verification: {err}"));
                    }
                    break;
                }
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    // IO finish (non-destructive): may legitimately report EOF not yet
    // observed (e.g. an escapee still holding a pipe); that is recorded
    // honestly and can be re-finished after external cleanup.
    let (io_end, io_joined) = session.finish_io().await;

    session.hard_fail = hard_fail.clone();
    if let Some(detail) = &hard_fail {
        eprintln!("[a08-cancel] hard_fail: {detail}");
    }
    let report = build_report(
        session,
        direct_exit,
        session_empty,
        zombies,
        io_end,
        io_joined,
        &hard_fail,
        started.elapsed(),
    );
    session.state = LifecycleState::Terminal(report.status);
    session.last_report = Some(report.clone());
    report
}
