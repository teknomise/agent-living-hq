use crate::containment::Survey;
use crate::pidfd::SignalError;
use crate::procfs::{ProcError, ProcInfo};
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
    /// No process of the execution, and no orphan that might be one, was left below the Executor.
    pub subtree_verified: bool,
    pub io_end_observed: bool,
    pub io_workers_joined: bool,
    pub status: TerminalStatus,
    pub direct_exit: Option<DirectExit>,
    pub failure_detail: Option<String>,
    /// Living processes of the execution outside the root's session.
    pub escaped: Vec<u32>,
    /// Living orphans that could not be attributed to any execution. Never signalled.
    pub unattributed: Vec<u32>,
    pub zombies: Vec<u32>,
    pub elapsed: Duration,
    /// The grace period was not enough: SIGKILL was used.
    pub forced: bool,
}

const FORCE_BOUND: Duration = Duration::from_secs(5);
const REAP_BOUND: Duration = Duration::from_secs(5);
const VERIFY_BOUND: Duration = Duration::from_secs(5);

/// How long the last look waits for processes outside the session to end by themselves (a tool that
/// ends with its runtime) before they count as survivors.
const SETTLE_BOUND: Duration = Duration::from_secs(1);
/// A process may be forked while `/proc` is being read: only two clear looks in a row count.
const CONFIRM_PAUSE: Duration = Duration::from_millis(30);

async fn last_look(session: &mut OwnedSession) -> Result<Survey, ProcError> {
    let deadline = std::time::Instant::now() + SETTLE_BOUND;
    loop {
        let survey = session.survey()?;
        if survey.is_clear() {
            tokio::time::sleep(CONFIRM_PAUSE).await;
            let again = session.survey()?;
            if again.is_clear() {
                return Ok(again);
            }
        } else if std::time::Instant::now() >= deadline {
            return Ok(survey);
        }
        tokio::time::sleep(CONFIRM_PAUSE).await;
    }
}

/// The verdict. "Clean" needs a completed last look that found no process of this execution and no
/// orphan that might be one, on top of the reaped root and the ended output.
async fn conclude(
    session: &mut OwnedSession,
    direct_exit: Option<DirectExit>,
    (io_end_observed, io_workers_joined): (bool, bool),
    hard_fail: Option<String>,
    started: std::time::Instant,
) -> CancellationReport {
    let look = last_look(session).await;
    let pids = |v: Vec<&ProcInfo>| v.iter().map(|p| p.pid).collect::<Vec<u32>>();
    let (survey, unreadable) = match look {
        Ok(survey) => (survey, None),
        Err(err) => (Survey::default(), Some(format!("process survey: {err}"))),
    };
    let own = |p: &&ProcInfo| p.session == session.sid;
    let escaped = pids(
        survey
            .owned
            .iter()
            .filter(|p| p.is_active() && !own(p))
            .collect(),
    );
    let zombies = pids(
        survey
            .owned
            .iter()
            .filter(|p| p.is_zombie() && own(p))
            .collect(),
    );
    let unattributed = pids(survey.unattributed.iter().collect());
    let subtree_verified = unreadable.is_none() && survey.is_clear();
    let session_empty =
        unreadable.is_none() && !survey.owned.iter().any(|p| p.is_active() && own(&p));
    let direct_child_reaped = direct_exit.is_some();
    let status = if hard_fail.is_some() {
        TerminalStatus::Failed
    } else if !escaped.is_empty() {
        TerminalStatus::EscapeDetected
    } else if subtree_verified && direct_child_reaped && io_end_observed && io_workers_joined {
        TerminalStatus::VerifiedCleanWithinSession
    } else {
        TerminalStatus::CleanupIncomplete
    };
    CancellationReport {
        direct_child_reaped,
        session_empty,
        subtree_verified,
        io_end_observed,
        io_workers_joined,
        status,
        direct_exit,
        failure_detail: hard_fail.or(unreadable),
        escaped,
        unattributed,
        zombies,
        elapsed: started.elapsed(),
        forced: false,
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

    /// Look again after an unclean report, without signalling anything: the survivors may have
    /// ended by themselves.
    pub async fn refresh_outcome(&mut self) -> CancellationReport {
        let started = std::time::Instant::now();
        let direct_exit = match self.try_wait_direct() {
            Ok(Some(exit)) => Some(exit),
            _ => self
                .last_report
                .as_ref()
                .and_then(|r| r.direct_exit.clone()),
        };
        let io = self.finish_io().await;
        // An earlier failure to signal does not matter once everything is proven gone.
        let mut report = conclude(self, direct_exit, io, None, started).await;
        report.forced = self.last_report.as_ref().is_some_and(|r| r.forced);
        self.enter(LifecycleState::Terminal(report.status));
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
/// Idempotent: calls after a terminal VerifiedClean/Failed outcome send
/// no further signals; after Failed they only look again.
pub async fn cancel_tree(session: &mut OwnedSession, grace: Duration) -> CancellationReport {
    match session.last_report.as_ref().map(|r| r.status) {
        Some(TerminalStatus::VerifiedCleanWithinSession) => {
            return session.last_report.clone().expect("just seen");
        }
        Some(TerminalStatus::Failed) => return session.refresh_outcome().await,
        _ => {}
    }
    let started = std::time::Instant::now();
    session.enter(LifecycleState::TerminatingGrace);
    let mut hard_fail: Option<String> = None;
    let mut direct_exit: Option<DirectExit> = None;
    let mut forced = session.last_report.as_ref().is_some_and(|r| r.forced);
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
            session.enter(LifecycleState::TerminatingForce);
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
                                forced = true;
                                let result = session.signal_member(member, libc::SIGKILL);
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

    session.enter(LifecycleState::Verifying);
    // Session emptiness: bounded census poll. Zombies are no longer running, but they get the same
    // chance to be reaped before the last look counts them.
    let deadline = std::time::Instant::now() + VERIFY_BOUND;
    loop {
        match session.census() {
            Ok(members) if members.is_empty() => break,
            Ok(_) => {}
            Err(err) => {
                hard_fail.get_or_insert_with(|| format!("census during verification: {err}"));
                break;
            }
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // IO finish (non-destructive): may legitimately report EOF not yet
    // observed (e.g. an escapee still holding a pipe); that is recorded
    // honestly and can be re-finished after external cleanup.
    let io = session.finish_io().await;

    if let Some(detail) = &hard_fail {
        eprintln!("[a08-cancel] hard_fail: {detail}");
    }
    let mut report = conclude(session, direct_exit, io, hard_fail, started).await;
    report.forced = forced;
    session.enter(LifecycleState::Terminal(report.status));
    session.last_report = Some(report.clone());
    report
}
