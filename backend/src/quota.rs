//! Quota-aware execution control (E04.10), schema v14.
//!
//! What is known about a provider comes only from what the runtime reported while it ran an
//! instruction: the type of a failure, its HTTP status, and the time it named, if it named one.
//! Nothing is asked of a provider and nothing is estimated. One row per model; a failure of one
//! model says nothing about another. No row means "unknown", and unknown never holds anything back.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::session_state::RegistryError;
use surrealdb::types::SurrealValue;

pub const AVAILABLE: &str = "available";
pub const RATE_LIMITED: &str = "rate_limited";
pub const EXHAUSTED: &str = "exhausted";
pub const TEMPORARILY_UNAVAILABLE: &str = "temporarily_unavailable";
pub const AUTH_REQUIRED: &str = "auth_required";
pub const UNKNOWN: &str = "unknown";

/// The first pause after a failure that names no time, and the longest one.
pub const BACKOFF_MS: i64 = 30_000;
const BACKOFF_MAX_MS: i64 = 30 * 60_000;

/// An observation older than this is shown as old.
const FRESH_MS: i64 = 15 * 60_000;

/// The state a reported error type stands for. `None`: it says nothing about availability (a
/// refused request, a content filter, an error nobody classified).
pub fn status_of(error_type: &str) -> Option<&'static str> {
    Some(match error_type.strip_prefix("provider.")? {
        "rate-limit" => RATE_LIMITED,
        "quota"
        | "free-limit"
        | "go-limit"
        | "budget-limit"
        | "model-budget-limit"
        | "chatgpt-limit"
        | "chatgpt-workspace-limit" => EXHAUSTED,
        "auth" | "go-access" => AUTH_REQUIRED,
        "internal" | "transport" | "timeout" => TEMPORARILY_UNAVAILABLE,
        _ => return None,
    })
}

#[derive(Debug, Clone, Default, SurrealValue)]
pub struct Limit {
    /// `provider/model`; empty = the runtime did not say which.
    pub model: String,
    /// The runtime configurations (digests) under which a new session got this model: where one
    /// of them is in force, this is still what a session without a model would use.
    pub routes: Vec<String>,
    pub status: String,
    pub error_type: String,
    pub reason: String,
    /// `provider` (it named the time), `runtime` (the runtime's own schedule), `backoff` or empty.
    pub retry_source: String,
    /// 0 = no time is known.
    pub retry_at_ms: i64,
    pub observed_ms: i64,
    /// Attempts in a row that ran into this.
    pub failures: i64,
    pub attempt_id: String,
    /// The report this row was written from, so that reading it again changes nothing.
    pub event_id: String,
    pub cleared_by: String,
}

/// One thing the runtime reported.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub event_id: String,
    pub error_type: String,
    pub message: String,
    /// The provider's `retry-after`.
    pub retry_after_ms: Option<i64>,
    /// When the runtime itself will try again.
    pub next_retry_ms: Option<i64>,
    pub observed_ms: i64,
}

impl Limit {
    /// The row after `report` about `attempt_id`; `None` if it changes nothing.
    pub fn after(
        before: Option<&Limit>,
        model: &str,
        attempt_id: &str,
        report: &Report,
        backoff_ms: i64,
    ) -> Option<Limit> {
        let status = status_of(&report.error_type)?;
        if before.is_some_and(|l| l.event_id == report.event_id) {
            return None;
        }
        let failures = match before.filter(|l| l.status != AVAILABLE) {
            Some(l) if l.attempt_id == attempt_id => l.failures,
            Some(l) => l.failures + 1,
            None => 1,
        };
        let at = report.observed_ms;
        let timed = status != AUTH_REQUIRED;
        let (retry_at_ms, source) = match (report.retry_after_ms, report.next_retry_ms) {
            (Some(ms), _) if timed && ms > 0 => (at.saturating_add(ms), "provider"),
            (_, Some(next)) if timed => (next, "runtime"),
            _ if status == RATE_LIMITED || status == TEMPORARILY_UNAVAILABLE => {
                let doubled = backoff_ms.saturating_mul(1 << (failures - 1).clamp(0, 16));
                (at.saturating_add(doubled.min(BACKOFF_MAX_MS)), "backoff")
            }
            _ => (0, ""),
        };
        Some(Limit {
            model: model.to_string(),
            routes: before.map(|l| l.routes.clone()).unwrap_or_default(),
            status: status.to_string(),
            error_type: report.error_type.clone(),
            reason: report.message.chars().take(300).collect(),
            retry_source: source.to_string(),
            retry_at_ms,
            observed_ms: at,
            failures,
            attempt_id: attempt_id.to_string(),
            event_id: report.event_id.clone(),
            cleared_by: String::new(),
        })
    }

    /// Whether nothing that would use this model may be sent now.
    pub fn holds(&self, now_ms: i64) -> bool {
        match self.status.as_str() {
            RATE_LIMITED | TEMPORARILY_UNAVAILABLE => now_ms < self.retry_at_ms,
            EXHAUSTED => self.retry_at_ms == 0 || now_ms < self.retry_at_ms,
            AUTH_REQUIRED => true,
            _ => false,
        }
    }

    /// Whether it will not pass without a person.
    pub fn needs_somebody(&self) -> bool {
        self.status == AUTH_REQUIRED || (self.status == EXHAUSTED && self.retry_at_ms == 0)
    }

    /// Whether a session would use this model: the one its native session is on, or, for a session
    /// that has none yet, the one the configuration in force (`route`) was last seen to choose.
    /// `None`: the configuration cannot be asked, so whatever was a default stays one.
    pub fn applies(&self, session_model: &str, route: Option<&str>) -> bool {
        if !session_model.is_empty() {
            return self.model == session_model;
        }
        match route {
            Some(route) => self.routes.iter().any(|r| r == route),
            None => !self.routes.is_empty(),
        }
    }

    /// This model is what a session without a model gets under `route`.
    pub fn chosen_by(&mut self, route: &str) {
        if !route.is_empty() && !self.routes.iter().any(|r| r == route) {
            self.routes.push(route.to_string());
        }
    }

    pub fn is_fresh(&self, now_ms: i64) -> bool {
        now_ms - self.observed_ms < FRESH_MS
    }
}

/// The code a queued instruction waits for.
pub fn hold_code(status: &str) -> &'static str {
    match status {
        RATE_LIMITED => "PROVIDER_RATE_LIMITED",
        EXHAUSTED => "PROVIDER_QUOTA_EXHAUSTED",
        AUTH_REQUIRED => "PROVIDER_AUTH_REQUIRED",
        _ => "PROVIDER_UNAVAILABLE",
    }
}

const COLS: &str = "model, routes, status, error_type, reason, retry_source, retry_at_ms, \
                    observed_ms, failures, attempt_id, event_id, cleared_by";

impl Journal {
    pub(crate) async fn migrate_v14(&self) -> Result<(), String> {
        let mut sql = vec!["DEFINE TABLE quota_limit SCHEMAFULL;".to_string()];
        for field in COLS.split(',').map(str::trim) {
            let ty = match field {
                "routes" => "array<string>",
                "retry_at_ms" | "observed_ms" | "failures" => "int",
                _ => "string",
            };
            sql.push(format!("DEFINE FIELD {field} ON quota_limit TYPE {ty};"));
        }
        sql.push("DEFINE INDEX quota_limit_model ON quota_limit FIELDS model UNIQUE;".to_string());
        self.define(14, &sql).await?;
        Ok(())
    }

    pub async fn limits(&self) -> Result<Vec<Limit>, DbError> {
        let mut resp = self
            .client
            .query(format!("SELECT {COLS} FROM quota_limit ORDER BY model;"))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// Write the row of one model, unless something observed later is already there: a report is
    /// read again for as long as its attempt is looked at. A configuration chooses one model, so
    /// the others lose the ones this row has.
    pub async fn put_limit(&self, item: &Limit) -> Result<(), RegistryError> {
        retrying(|| async {
            let unmark = if item.routes.is_empty() {
                ""
            } else {
                "UPDATE quota_limit SET routes=array::difference(routes, $routes) \
                 WHERE model!=$model; "
            };
            self.client
                .query(format!(
                    "BEGIN; IF array::len((SELECT VALUE model FROM quota_limit WHERE \
                     model=$model AND observed_ms > $observed)) = 0 {{ {unmark}UPSERT quota_limit \
                     CONTENT $item WHERE model=$model RETURN NONE; }}; COMMIT;"
                ))
                .bind(("observed", item.observed_ms))
                .bind(("routes", item.routes.clone()))
                .bind(("model", item.model.clone()))
                .bind(("item", item.clone()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// The runtime got an answer from this model.
    pub async fn limit_succeeded(
        &self,
        model: &str,
        route: &str,
        attempt_id: &str,
        event_id: &str,
        now_ms: i64,
    ) -> Result<(), RegistryError> {
        let before = self.limits().await?.into_iter().find(|l| l.model == model);
        if before.as_ref().is_some_and(|l| l.event_id == event_id) {
            return Ok(());
        }
        let mut row = Limit {
            model: model.to_string(),
            routes: before.map(|l| l.routes).unwrap_or_default(),
            status: AVAILABLE.to_string(),
            observed_ms: now_ms,
            attempt_id: attempt_id.to_string(),
            event_id: event_id.to_string(),
            ..Limit::default()
        };
        row.chosen_by(route);
        self.put_limit(&row).await
    }

    /// A person says to try again. `false`: there was nothing to clear.
    pub async fn clear_limit(
        &self,
        model: &str,
        by: &str,
        now_ms: i64,
    ) -> Result<bool, RegistryError> {
        // One statement: a failure written meanwhile is not replaced by an older copy of the row.
        retrying(|| async {
            let mut resp = self
                .client
                .query(
                    "UPDATE quota_limit SET status=$status, retry_at_ms=0, retry_source='', \
                     failures=0, observed_ms=$now, cleared_by=$by \
                     WHERE model=$model AND status!=$available RETURN VALUE model;",
                )
                .bind(("model", model.to_string()))
                .bind(("status", UNKNOWN))
                .bind(("available", AVAILABLE))
                .bind(("by", by.to_string()))
                .bind(("now", now_ms))
                .run()
                .await?;
            let cleared: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!cleared.is_empty())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: &str, retry_after_ms: Option<i64>, event: &str) -> Report {
        Report {
            event_id: event.to_string(),
            error_type: kind.to_string(),
            retry_after_ms,
            observed_ms: 1000,
            ..Report::default()
        }
    }

    #[test]
    fn only_availability_errors_say_something() {
        for kind in [
            "provider.invalid-request",
            "provider.content-filter",
            "provider.unknown",
            "output-limit",
            "",
        ] {
            assert_eq!(status_of(kind), None, "{kind}");
        }
        assert_eq!(status_of("provider.free-limit"), Some(EXHAUSTED));
        assert_eq!(status_of("provider.go-access"), Some(AUTH_REQUIRED));
    }

    #[test]
    fn a_time_is_taken_only_from_who_named_it() {
        let quota = Limit::after(None, "p/m", "a1", &report("provider.quota", None, "e1"), 10);
        let quota = quota.unwrap();
        assert_eq!((quota.retry_at_ms, quota.retry_source.as_str()), (0, ""));
        assert!(quota.holds(i64::MAX) && quota.needs_somebody());
        let named = report("provider.quota", Some(50), "e2");
        let named = Limit::after(None, "p/m", "a1", &named, 10).unwrap();
        assert!(named.holds(1049) && !named.holds(1050) && !named.needs_somebody());
    }

    #[test]
    fn backoff_grows_with_attempts_not_with_reports() {
        let first = report("provider.rate-limit", None, "e1");
        let one = Limit::after(None, "p/m", "a1", &first, 100).unwrap();
        assert_eq!(one.retry_at_ms, 1100);
        assert!(Limit::after(Some(&one), "p/m", "a1", &first, 100).is_none());
        let again = report("provider.rate-limit", None, "e2");
        let same = Limit::after(Some(&one), "p/m", "a1", &again, 100).unwrap();
        assert_eq!((same.failures, same.retry_at_ms), (1, 1100));
        let next = report("provider.rate-limit", None, "e3");
        let two = Limit::after(Some(&same), "p/m", "a2", &next, 100).unwrap();
        assert_eq!((two.failures, two.retry_at_ms), (2, 1200));
    }
}
