//! Quota-aware execution control (E04.10), schema v14.
//!
//! What is known about a provider comes only from what the runtime reported while it ran an
//! instruction: the type of a failure, its HTTP status, and the time it named, if it named one.
//! Nothing is asked of a provider and nothing is estimated. No row means "unknown", and unknown
//! never holds anything back.
//!
//! E05 batch 4.0: a row is what is known about one model under one key and, where it matters, one
//! endpoint ([`Source`]). Accounts have no provider login of their own: they share the Executor's,
//! unless the folder of a session names a key. A refused allowance belongs to the key, wherever it
//! is used; a refused login to the key at that endpoint; an outage to the endpoint, whoever asks.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::runtime::{Source, HOST_CREDENTIAL, USUAL_ENDPOINT};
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
    /// The key this is about; empty = whatever key.
    pub credential: String,
    /// The endpoint this is about; empty = whatever endpoint.
    pub endpoint: String,
    /// Whose instruction ran into it; only they are told what the provider said.
    pub principal: String,
    /// The one waiting instruction that may be sent in spite of this, to find out.
    pub probe_attempt: String,
    pub probe_ms: i64,
}

/// What a report of this kind is about, as `(credential, endpoint)`.
/// The models a session without one would get now: what the configuration in force names, and
/// what it (`route`) was last seen to choose. Empty: nobody can say.
pub fn defaults_of<'a>(
    limits: &'a [Limit],
    named: Option<&'a str>,
    route: Option<&str>,
) -> Vec<&'a str> {
    let seen = route.and_then(|route| {
        limits
            .iter()
            .filter(|l| l.routes.iter().any(|r| r == route))
            .max_by_key(|l| l.observed_ms)
    });
    named
        .into_iter()
        .chain(seen.map(|l| l.model.as_str()))
        .collect()
}

pub fn scope_of(status: &str, source: &Source) -> (String, String) {
    let (key, at) = (source.credential.clone(), source.endpoint.clone());
    match status {
        AUTH_REQUIRED => (key, at),
        TEMPORARILY_UNAVAILABLE => (String::new(), at),
        // The shared login at an address of the folder's own is told apart by the address.
        _ if key == HOST_CREDENTIAL && at != USUAL_ENDPOINT => (key, at),
        _ => (key, String::new()),
    }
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
        // Neither being told to slow down nor the runtime's own schedule shows that an allowance
        // used up is back: only an answer does, or a time the provider named for it.
        let used_up =
            before.filter(|l| l.status == EXHAUSTED && (l.retry_at_ms == 0 || at < l.retry_at_ms));
        // Only a time the provider named is kept: the runtime's own shows nothing.
        let named = |l: &Limit| match l.retry_source.as_str() {
            "provider" => l.retry_at_ms,
            _ => 0,
        };
        let (status, retry_at_ms, source) = match used_up {
            Some(l) if status == RATE_LIMITED || (status == EXHAUSTED && source != "provider") => {
                match named(l) {
                    0 => (EXHAUSTED, 0, ""),
                    t => (EXHAUSTED, t.max(retry_at_ms), "provider"),
                }
            }
            _ => (status, retry_at_ms, source),
        };
        Some(Limit {
            model: model.to_string(),
            routes: before.map(|l| l.routes.clone()).unwrap_or_default(),
            probe_attempt: before.map(|l| l.probe_attempt.clone()).unwrap_or_default(),
            probe_ms: before.map_or(0, |l| l.probe_ms),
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
            ..Limit::default()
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

    /// Whether `principal` may be told of this where it is not known which key they use: what
    /// they ran into themselves, or what is about the shared login at the usual address.
    pub fn concerns(&self, principal: &str) -> bool {
        self.principal == principal
            || (["", HOST_CREDENTIAL].contains(&self.credential.as_str())
                && ["", USUAL_ENDPOINT].contains(&self.endpoint.as_str()))
    }

    /// Whether this is about what `source` uses. `None`: it is not known what is used, so it may
    /// be.
    pub fn covers(&self, source: Option<&Source>) -> bool {
        source.is_none_or(|s| {
            let shared = |mine: &str, usual: &str| mine == usual && !s.independent;
            // From before the keys were kept apart: what the shared login ran into.
            if self.credential.is_empty() && self.endpoint.is_empty() {
                return !s.independent;
            }
            (self.credential.is_empty()
                || self.credential == s.credential
                || shared(&self.credential, HOST_CREDENTIAL))
                && (self.endpoint.is_empty()
                    || self.endpoint == s.endpoint
                    || shared(&self.endpoint, USUAL_ENDPOINT))
        })
    }

    /// Whether an answer obtained with `source` shows that this no longer holds: only the same
    /// key, and for what is about an endpoint, the same endpoint.
    pub fn answered_by(&self, source: &Source) -> bool {
        // An answer from another address shows nothing about the shared one.
        let shared_login = ["", HOST_CREDENTIAL].contains(&self.credential.as_str());
        if shared_login && self.endpoint.is_empty() && source.endpoint != USUAL_ENDPOINT {
            return false;
        }
        let key = if self.credential.is_empty() {
            // An outage is about the endpoint; a row from before v17, about the shared login.
            !self.endpoint.is_empty() || source.credential == HOST_CREDENTIAL
        } else {
            self.credential == source.credential
        };
        key && (self.endpoint.is_empty() || self.endpoint == source.endpoint)
    }

    /// The model is `provider/model`.
    pub fn provider(&self) -> &str {
        self.model.split('/').next().unwrap_or("")
    }

    /// Whether it will not pass without a person.
    pub fn needs_somebody(&self) -> bool {
        self.status == AUTH_REQUIRED || (self.status == EXHAUSTED && self.retry_at_ms == 0)
    }

    /// Whether a session would use this model: the one its native session is on, or, for a session
    /// that has none yet, one of `defaults` (see `defaults_of`). Not knowing what it would get is
    /// not knowing that it is another model: whatever was a default stays one.
    pub fn applies(&self, session_model: &str, defaults: &[&str]) -> bool {
        if !session_model.is_empty() {
            return self.model == session_model;
        }
        match defaults {
            [] => !self.routes.is_empty(),
            known => known.contains(&self.model.as_str()),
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

const V14_COLS: &str = "model, routes, status, error_type, reason, retry_source, \
                        retry_at_ms, observed_ms, failures, attempt_id, event_id, cleared_by";
const COLS: &str = "model, routes, status, error_type, reason, retry_source, retry_at_ms, \
                    observed_ms, failures, attempt_id, event_id, cleared_by, credential, \
                    endpoint, principal, probe_attempt, probe_ms";

impl Journal {
    pub(crate) async fn migrate_v14(&self) -> Result<(), String> {
        let mut sql = vec!["DEFINE TABLE quota_limit SCHEMAFULL;".to_string()];
        for field in V14_COLS.split(',').map(str::trim) {
            let ty = match field {
                "routes" => "array<string>",
                "retry_at_ms" | "observed_ms" | "failures" => "int",
                _ => "string",
            };
            sql.push(format!("DEFINE FIELD {field} ON quota_limit TYPE {ty};"));
        }
        self.define(14, &sql).await?;
        Ok(())
    }

    /// One row per model, key and endpoint. A row written before is about every key and endpoint:
    /// it is not known which one it was, and a hold is not to be lost.
    pub(crate) async fn migrate_v17(&self) -> Result<(), String> {
        let mut sql: Vec<String> = ["credential", "endpoint", "principal", "probe_attempt"]
            .map(|f| format!("DEFINE FIELD {f} ON quota_limit TYPE string DEFAULT '';"))
            .to_vec();
        sql.extend(
            [
                "DEFINE FIELD probe_ms ON quota_limit TYPE int DEFAULT 0;",
                "UPDATE quota_limit SET credential=credential OR '', endpoint=endpoint OR '', \
                 principal=principal OR '', probe_attempt=probe_attempt OR '', \
                 probe_ms=probe_ms OR 0;",
                "REMOVE INDEX IF EXISTS quota_limit_model ON quota_limit;",
                "DEFINE INDEX quota_limit_scope ON quota_limit \
                 FIELDS model, credential, endpoint UNIQUE;",
            ]
            .map(String::from),
        );
        self.define(17, &sql).await
    }

    pub async fn limits(&self) -> Result<Vec<Limit>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {COLS} FROM quota_limit ORDER BY model, credential, endpoint;"
            ))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// Write one row, unless something observed later is already there: a report is read again
    /// for as long as its attempt is looked at. A configuration chooses one model, so the other
    /// models lose the ones this row has.
    pub async fn put_limit(&self, item: &Limit) -> Result<(), RegistryError> {
        const HERE: &str = "model=$model AND credential=$credential AND endpoint=$endpoint";
        retrying(|| async {
            let unmark = if item.routes.is_empty() {
                ""
            } else {
                "UPDATE quota_limit SET routes=array::complement(routes, $routes) \
                 WHERE model!=$model; "
            };
            self.client
                .query(format!(
                    "BEGIN; IF array::len((SELECT VALUE model FROM quota_limit WHERE \
                     {HERE} AND observed_ms > $observed)) = 0 {{ {unmark}UPSERT quota_limit \
                     CONTENT $item WHERE {HERE} RETURN NONE; }}; COMMIT;"
                ))
                .bind(("observed", item.observed_ms))
                .bind(("routes", item.routes.clone()))
                .bind(("model", item.model.clone()))
                .bind(("credential", item.credential.clone()))
                .bind(("endpoint", item.endpoint.clone()))
                .bind(("item", item.clone()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    /// The runtime got an answer from this model: what was held against that key and endpoint
    /// holds no longer.
    pub async fn limit_succeeded(
        &self,
        model: &str,
        route: &str,
        source: &Source,
        principal: &str,
        attempt_id: &str,
        event_id: &str,
        now_ms: i64,
    ) -> Result<(), RegistryError> {
        let of_model: Vec<Limit> = self
            .limits()
            .await?
            .into_iter()
            .filter(|l| l.model == model)
            .collect();
        if of_model.iter().any(|l| l.event_id == event_id) {
            return Ok(());
        }
        let mut answered: Vec<(String, String)> = of_model
            .iter()
            .filter(|l| l.answered_by(source))
            .map(|l| (l.credential.clone(), l.endpoint.clone()))
            .collect();
        let own = scope_of(EXHAUSTED, source);
        if !answered.contains(&own) {
            answered.push(own);
        }
        let mut row = Limit {
            model: model.to_string(),
            routes: routes_of(&of_model),
            status: AVAILABLE.to_string(),
            principal: principal.to_string(),
            observed_ms: now_ms,
            attempt_id: attempt_id.to_string(),
            event_id: event_id.to_string(),
            ..Limit::default()
        };
        row.chosen_by(route);
        for (credential, endpoint) in answered {
            row.credential = credential;
            row.endpoint = endpoint;
            self.put_limit(&row).await?;
        }
        Ok(())
    }

    /// Let exactly this waiting instruction pass this row. `false`: another one was named
    /// meanwhile.
    pub async fn allow_probe(
        &self,
        row: &Limit,
        attempt_id: &str,
        now_ms: i64,
    ) -> Result<bool, RegistryError> {
        retrying(|| async {
            let mut resp = self
                .client
                .query(
                    "UPDATE quota_limit SET probe_attempt=$probe, probe_ms=$now WHERE \
                     model=$model AND credential=$credential AND endpoint=$endpoint AND \
                     probe_attempt=$before AND event_id=$event RETURN VALUE model;",
                )
                .bind(("probe", attempt_id.to_string()))
                .bind(("now", now_ms))
                .bind(("model", row.model.clone()))
                .bind(("credential", row.credential.clone()))
                .bind(("endpoint", row.endpoint.clone()))
                .bind(("before", row.probe_attempt.clone()))
                .bind(("event", row.event_id.clone()))
                .run()
                .await?;
            let marked: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!marked.is_empty())
        })
        .await
    }
}

/// The configurations that chose a model, whatever key they used.
pub fn routes_of<'a>(rows: impl IntoIterator<Item = &'a Limit>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for route in rows.into_iter().flat_map(|l| &l.routes) {
        if !all.contains(route) {
            all.push(route.clone());
        }
    }
    all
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
