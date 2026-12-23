//! One way to talk to SurrealDB and one classification of what can go wrong (R2C F5).
//!
//! Every statement goes through `Run::run`: it has a deadline, collects the errors of ALL
//! statements and classifies the cause. `retrying` is the only retry loop of the registry.
//!
//! What SurrealDB 4.0.2 + SDK 4.1.0 really report (measured, see `docs/verification/e04-b1-r2c`):
//!   * a lost write race carries the structured detail `QueryError::TransactionConflict`;
//!   * `THROW` is `Thrown`, a server-side `TIMEOUT` is `QueryError::TimedOut`;
//!   * the other statements of a failed transaction only say `NotExecuted` / `Cancelled`;
//!   * a unique-index or `ASSERT` violation arrives as `Internal` with text only, so that one case
//!     is recognised by its text;
//!   * a query on a connection whose database is gone or frozen never returns, so without a
//!     deadline every request would hang.

use crate::session_state::RegistryError;
use std::fmt;
use std::future::{Future, IntoFuture};
use std::time::Duration;
use surrealdb::types::QueryError;
use surrealdb::IndexedResults;

/// Longest wait for the answer to one ordinary query.
pub const QUERY_DEADLINE: Duration = Duration::from_secs(10);
/// Longest wait for one schema or whole-table statement at startup.
pub const MIGRATION_DEADLINE: Duration = Duration::from_secs(300);
/// Thrown by the revision guard of a registry transaction.
pub(crate) const REV_CONFLICT: &str = "REGISTRY_REV_CONFLICT";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbFault {
    /// The database aborted the transaction because another one wrote the same record.
    Conflict,
    /// The registry revision moved between reading and writing.
    StaleRevision,
    /// The data violates a unique index, an assertion or a field type.
    Constraint,
    /// The database gave up on the statement after its own time limit.
    Timeout,
    /// No connection, or no answer within the deadline. Whether a write took effect is unknown.
    Unavailable,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbError {
    pub fault: DbFault,
    /// The original cause as the database stated it.
    pub message: String,
}

impl DbError {
    /// Nothing was written, and reading again gives a fresh basis: safe to repeat.
    pub fn is_contention(&self) -> bool {
        matches!(self.fault, DbFault::Conflict | DbFault::StaleRevision)
    }

    fn unanswered(deadline: Duration) -> Self {
        Self {
            fault: DbFault::Unavailable,
            message: format!("no answer from the database within {deadline:?}"),
        }
    }

    /// Classify the errors of one request, given in statement order.
    fn from_statements(errors: &[surrealdb::Error]) -> Self {
        let consequence = |e: &surrealdb::Error| {
            matches!(
                e.query_details(),
                Some(QueryError::NotExecuted | QueryError::Cancelled)
            )
        };
        // A conflict is only known at COMMIT, the last statement.
        let cause = errors
            .iter()
            .find(|e| classify(e) == DbFault::Conflict)
            .or_else(|| errors.iter().find(|e| !consequence(e)))
            .or(errors.first());
        match cause {
            Some(e) => Self {
                fault: classify(e),
                message: e.to_string(),
            },
            None => Self {
                fault: DbFault::Internal,
                message: "unspecified database error".into(),
            },
        }
    }
}

fn classify(e: &surrealdb::Error) -> DbFault {
    match e.query_details() {
        Some(QueryError::TransactionConflict) => return DbFault::Conflict,
        Some(QueryError::TimedOut { .. }) => return DbFault::Timeout,
        _ => {}
    }
    let text = e.message();
    if e.is_thrown() && text.contains(REV_CONFLICT) {
        DbFault::StaleRevision
    } else if e.is_connection() {
        DbFault::Unavailable
    } else if e.is_already_exists()
        || (e.is_validation() && text.contains("coerce"))
        || (e.is_internal()
            && (text.contains("already contains") || text.contains("must conform to")))
    {
        DbFault::Constraint
    } else {
        DbFault::Internal
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DbError {}

impl From<surrealdb::Error> for DbError {
    fn from(e: surrealdb::Error) -> Self {
        Self::from_statements(&[e])
    }
}

/// For the E02/E03 journal functions that still answer with text.
impl From<DbError> for String {
    fn from(e: DbError) -> String {
        e.message
    }
}

impl From<DbError> for RegistryError {
    fn from(e: DbError) -> Self {
        match e.fault {
            DbFault::Conflict | DbFault::StaleRevision => Self::Conflict(e.message),
            DbFault::Constraint => Self::Constraint(e.message),
            DbFault::Timeout => Self::Timeout(e.message),
            DbFault::Unavailable => Self::Unavailable(e.message),
            DbFault::Internal => Self::Db(e.message),
        }
    }
}

/// Send a query (all its statements must succeed).
pub(crate) trait Run: Sized {
    fn run_within(
        self,
        deadline: Duration,
    ) -> impl Future<Output = Result<IndexedResults, DbError>> + Send;

    fn run(self) -> impl Future<Output = Result<IndexedResults, DbError>> + Send {
        self.run_within(QUERY_DEADLINE)
    }
}

impl<Q> Run for Q
where
    Q: IntoFuture<Output = Result<IndexedResults, surrealdb::Error>> + Send,
    Q::IntoFuture: Send,
{
    async fn run_within(self, deadline: Duration) -> Result<IndexedResults, DbError> {
        let mut resp = tokio::time::timeout(deadline, self.into_future())
            .await
            .map_err(|_| DbError::unanswered(deadline))??;
        let mut errors: Vec<_> = resp.take_errors().into_iter().collect();
        if errors.is_empty() {
            return Ok(resp);
        }
        errors.sort_by_key(|(statement, _)| *statement);
        let errors: Vec<_> = errors.into_iter().map(|(_, e)| e).collect();
        Err(DbError::from_statements(&errors))
    }
}

/// How one round of read-decide-commit ended without a result.
pub(crate) enum Stop {
    /// The database did not commit (or could not be read).
    Fault(DbError),
    /// The registry decided against it.
    Refused(RegistryError),
}

impl From<DbError> for Stop {
    fn from(e: DbError) -> Self {
        Self::Fault(e)
    }
}

impl From<RegistryError> for Stop {
    fn from(e: RegistryError) -> Self {
        Self::Refused(e)
    }
}

/// Rounds before a contended write gives up (about two seconds in total).
const MAX_ROUNDS: u32 = 30;
/// Tries before a constraint violation or internal error is final: a constraint can also be the
/// trace of a race, which the next read settles.
const MAX_FAULTS: u32 = 3;

/// Pause before round `round + 1`, or `None` to give up. Unavailability and timeouts are never
/// repeated here: the caller has already waited, and piling up would only add load.
fn pause_after(fault: DbFault, round: u32, faults: u32, jitter_ms: u64) -> Option<Duration> {
    let again = match fault {
        DbFault::Conflict | DbFault::StaleRevision => true,
        DbFault::Constraint | DbFault::Internal => faults < MAX_FAULTS,
        DbFault::Timeout | DbFault::Unavailable => false,
    };
    (again && round < MAX_ROUNDS)
        .then(|| Duration::from_millis(5 * u64::from(round.min(12)) + jitter_ms))
}

/// Run read-decide-commit rounds until one commits, the registry refuses, or retrying is pointless.
/// `round` must contain database work only: it may run many times, so an external effect (a spawn)
/// never belongs in it.
pub(crate) async fn retrying<T, F, Fut>(mut round: F) -> Result<T, RegistryError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Stop>>,
{
    let (mut rounds, mut faults) = (0, 0);
    loop {
        let e = match round().await {
            Ok(v) => return Ok(v),
            Err(Stop::Refused(e)) => return Err(e),
            Err(Stop::Fault(e)) => e,
        };
        rounds += 1;
        faults += u32::from(!e.is_contention());
        // Racing writers must not retry in step; the clock's microseconds are jitter enough.
        let jitter = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::from(d.subsec_micros()) % 25);
        match pause_after(e.fault, rounds, faults, jitter) {
            Some(pause) => tokio::time::sleep(pause).await,
            None => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use surrealdb::types::ConnectionError;
    use surrealdb::Error;

    fn fault(errors: &[Error]) -> DbFault {
        DbError::from_statements(errors).fault
    }

    fn not_executed() -> Error {
        Error::query(
            "The query was not executed due to a failed transaction".into(),
            QueryError::NotExecuted,
        )
    }

    /// The shapes the real server sends (messages copied from it).
    #[test]
    fn faults_are_told_apart_and_the_cause_is_kept() {
        let conflict = Error::query(
            "Cannot COMMIT: Transaction conflict".into(),
            QueryError::TransactionConflict,
        );
        let e = DbError::from_statements(&[not_executed(), not_executed(), conflict]);
        assert_eq!(e.fault, DbFault::Conflict);
        assert!(e.message.contains("Transaction conflict"), "{e}");

        let e = DbError::from_statements(&[
            not_executed(),
            Error::thrown(format!("An error occurred: {REV_CONFLICT}")),
            not_executed(),
        ]);
        assert_eq!(e.fault, DbFault::StaleRevision);
        assert_eq!(
            fault(&[Error::thrown("An error occurred: other".into())]),
            DbFault::Internal
        );

        let unique = "Database index `ta` already contains 'x', with record `t:1`";
        let e = DbError::from_statements(&[not_executed(), Error::internal(unique.into())]);
        assert_eq!(e.fault, DbFault::Constraint);
        assert!(e.message.contains(unique), "{e}");
        let assertion = "Found '' for field `a`, but field must conform to: $value != ''";
        assert_eq!(
            fault(&[Error::internal(assertion.into())]),
            DbFault::Constraint
        );

        let timed_out = QueryError::TimedOut {
            duration: Duration::from_millis(50),
        };
        assert_eq!(
            fault(&[Error::query("exceeded the timeout".into(), timed_out)]),
            DbFault::Timeout
        );
        assert_eq!(
            fault(&[Error::connection(
                "Connection reset".into(),
                ConnectionError::ConnectionFailed
            )]),
            DbFault::Unavailable
        );
        assert_eq!(
            fault(&[Error::validation(
                "Couldn't coerce value for field `n`".into(),
                None
            )]),
            DbFault::Constraint
        );
        assert_eq!(
            fault(&[Error::validation("Parse error".into(), None)]),
            DbFault::Internal
        );
        assert_eq!(fault(&[Error::internal("boom".into())]), DbFault::Internal);
        assert_eq!(fault(&[not_executed()]), DbFault::Internal);
    }

    #[test]
    fn only_contention_is_retried_patiently_and_never_without_end() {
        for f in [DbFault::Conflict, DbFault::StaleRevision] {
            assert!(pause_after(f, 1, 0, 0).is_some());
            assert!(pause_after(f, MAX_ROUNDS - 1, 0, 24).is_some());
            assert!(pause_after(f, MAX_ROUNDS, 0, 0).is_none());
        }
        for f in [DbFault::Constraint, DbFault::Internal] {
            assert!(pause_after(f, 1, 1, 0).is_some());
            assert!(pause_after(f, 3, MAX_FAULTS, 0).is_none());
        }
        for f in [DbFault::Timeout, DbFault::Unavailable] {
            assert!(pause_after(f, 1, 1, 0).is_none(), "{f:?}");
        }
        let longest: Duration = (1..MAX_ROUNDS)
            .filter_map(|r| pause_after(DbFault::Conflict, r, 0, 24))
            .sum();
        assert!(longest < Duration::from_secs(3), "{longest:?}");
    }

    #[tokio::test]
    async fn a_round_is_repeated_only_for_the_faults_that_allow_it() {
        for (f, want) in [
            (DbFault::Conflict, MAX_ROUNDS),
            (DbFault::Constraint, MAX_FAULTS),
            (DbFault::Unavailable, 1),
            (DbFault::Timeout, 1),
        ] {
            let calls = Cell::new(0);
            let r: Result<(), _> = retrying(|| async {
                calls.set(calls.get() + 1);
                Err(DbError {
                    fault: f,
                    message: "cause".into(),
                }
                .into())
            })
            .await;
            assert_eq!(calls.get(), want, "{f:?}");
            assert!(r.unwrap_err().to_string().contains("cause"));
        }
        let calls = Cell::new(0);
        let r: Result<(), _> = retrying(|| async {
            calls.set(calls.get() + 1);
            Err(RegistryError::NotFound("x".into()).into())
        })
        .await;
        assert_eq!(
            (calls.get(), r),
            (1, Err(RegistryError::NotFound("x".into())))
        );
    }
}
