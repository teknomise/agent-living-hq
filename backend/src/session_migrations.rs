//! Session registry schema (versions 2-13) and repair of historical rows.
//!
//! Every step runs at EVERY Control Plane start and is idempotent; `schema_version` only records
//! when a version was first applied. An interrupted start is therefore completed by the next one.
//!
//! Rules for historical data (R2A, R2C F7):
//!   * repair only what the data itself determines, and keep the original value;
//!   * never conclude that a process ended from a timestamp, a missing claim or an odd value;
//!   * whatever stays ambiguous keeps blocking new execution (an unresolved phase or a claim is
//!     what blocks, see `Journal::open_attempt`);
//!   * a repair and its `registry_diagnostic` row commit together; a finding is recorded once;
//!   * one bad row is recorded and skipped: its session stays as it was, the start goes on. A
//!     database that does not answer still aborts the start.

use crate::db::{retrying, DbError, DbFault, Run, MIGRATION_DEADLINE};
use crate::journal::Journal;
use crate::session_state::{
    AttemptPhase, ExecutionState, RegistryError, ATTEMPT_PHASES, EXECUTION_STATES,
};
use crate::session_store::{ActiveClaim, SessionFacts, ENDED_PHASES, SESSION_GUARD};
use std::collections::{BTreeMap, HashMap, HashSet};
use surrealdb::engine::any::Any;
use surrealdb::method::Query;
use surrealdb::types::SurrealValue;

/// Records a finding unless the same finding is already there. Runs inside a transaction.
const DIAGNOSTIC: &str = "IF array::len((SELECT VALUE diag_id FROM registry_diagnostic \
      WHERE diag_id = $diag_id)) = 0 { CREATE registry_diagnostic SET diag_id=$diag_id, \
      sid=$diag_sid, attempt_id=$diag_attempt, code=$diag_code, detail=$diag_detail, \
      created_ms=$diag_now; };";

/// One finding about contradictory historical data.
#[derive(Debug)]
struct Finding<'a> {
    sid: &'a str,
    /// Empty when the finding is about the session itself.
    attempt_id: &'a str,
    code: &'static str,
    detail: String,
}

/// The attempt columns the repair steps look at.
#[derive(Debug, Clone, SurrealValue)]
struct AttemptRow {
    attempt_id: String,
    sid: String,
    attempt_no: i64,
    phase: String,
    ended_ms: i64,
}

fn quoted(values: impl Iterator<Item = &'static str>) -> String {
    values
        .map(|v| format!("'{v}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn now() -> i64 {
    crate::events::now_ms() as i64
}

impl Journal {
    /// All registry steps, in order.
    pub(crate) async fn migrate_registry(&self) -> Result<(), String> {
        // E03: additive session/attempt schema (versions 2, 3).
        self.migrate_v2().await?;
        self.migrate_v3().await?;
        // Must precede v4, whose constraints refuse any write to a row with an unknown value.
        self.quarantine_unknown_values().await?;
        self.migrate_v4().await?;
        self.migrate_v5().await?;
        self.migrate_v6().await?;
        self.migrate_v7().await?;
        // E04.06: the command ledger (`command_ledger`).
        let first_time = !self.version_recorded(8).await?;
        self.migrate_v8(first_time).await?;
        self.record_version(8).await?;
        // E04.02: why an attempt cannot be observed or proven. Older rows have none.
        let field = "DEFINE FIELD disturbance_json ON execution_attempt TYPE option<string>;";
        self.define(9, &[field.to_string()]).await?;
        self.record_version(9).await?;
        self.migrate_v10().await?;
        self.record_version(10).await?;
        // E04.03, E04.04: the queue and the workspace reservations (`queue_store`).
        self.migrate_v11().await?;
        self.record_version(11).await?;
        self.migrate_v12().await?;
        self.record_version(12).await?;
        // E04.08, E04.09: checkpoints and the audit of recovery actions (`checkpoint`).
        self.migrate_v13().await?;
        self.record_version(13).await?;
        // E04.10: what the runtime reported about providers (`quota`).
        self.migrate_v14().await?;
        self.record_version(14).await?;
        // E0406-R2: revoked accounts survive a restart (`revocation`).
        self.migrate_v15().await?;
        self.record_version(15).await?;
        // E05: decisions about owners collide with each other (`revocation`).
        self.migrate_v16().await?;
        self.record_version(16).await?;
        // E05: what a provider refused is held for the key it was used with (`quota`).
        self.migrate_v17().await?;
        self.record_version(17).await
    }

    /// E04.05: what an attempt was given, and the row every admission has to pass. Older attempts
    /// have no reservation on record, and none is invented: admission counts them with the share of
    /// the policy in force.
    async fn migrate_v10(&self) -> Result<(), String> {
        let mut sql: Vec<String> = [
            ("res_cpu_milli", "int"),
            ("res_memory_bytes", "int"),
            ("res_pids", "int"),
            ("res_policy_rev", "string"),
            ("res_instance_id", "string"),
        ]
        .map(|(name, kind)| {
            format!("DEFINE FIELD {name} ON execution_attempt TYPE option<{kind}>;")
        })
        .to_vec();
        sql.extend(
            [
                "DEFINE TABLE resource_guard SCHEMAFULL;",
                "DEFINE FIELD name ON resource_guard TYPE string;",
                "DEFINE FIELD rev ON resource_guard TYPE int;",
                "DEFINE INDEX resource_guard_name ON resource_guard FIELDS name UNIQUE;",
                "IF array::len((SELECT VALUE rev FROM resource_guard WHERE name = 'host')) = 0 \
                   { CREATE resource_guard SET name = 'host', rev = 0; };",
            ]
            .map(String::from),
        );
        self.define(10, &sql).await
    }

    /// Apply schema statements that may have been applied before. Anything but "already exists"
    /// stops the start: without its constraints and unique indexes the registry is not safe.
    pub(crate) async fn define(&self, version: i64, statements: &[String]) -> Result<(), String> {
        for sql in statements {
            let applied = self
                .client
                .query(sql.clone())
                .run_within(MIGRATION_DEADLINE)
                .await;
            match applied {
                Ok(_) => {}
                Err(e) if e.message.contains("already exists") => {}
                Err(e) => return Err(format!("schema v{version} statement failed ({sql}): {e}")),
            }
        }
        Ok(())
    }

    async fn version_recorded(&self, version: i64) -> Result<bool, DbError> {
        let mut resp = self
            .client
            .query("SELECT VALUE version FROM schema_version WHERE version = $v;")
            .bind(("v", version))
            .run()
            .await?;
        let done: Vec<i64> = resp.take(0)?;
        Ok(!done.is_empty())
    }

    pub(crate) async fn record_version(&self, version: i64) -> Result<(), String> {
        if !self.version_recorded(version).await? {
            self.client
                .query("CREATE schema_version SET version=$v, applied_ms=$now;")
                .bind(("v", version))
                .bind(("now", now()))
                .run()
                .await?;
        }
        Ok(())
    }

    /// Schema version 2 (E03). Additive; E02 tables and data are untouched.
    pub async fn migrate_v2(&self) -> Result<(), String> {
        let statements = [
            "DEFINE TABLE agent_session SCHEMAFULL;",
            "DEFINE FIELD sid ON agent_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD owner_principal ON agent_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD client_request_id ON agent_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD workspace_id ON agent_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD workspace_name ON agent_session TYPE string;",
            "DEFINE FIELD runtime ON agent_session TYPE string;",
            "DEFINE FIELD native_session_id ON agent_session TYPE string;",
            "DEFINE FIELD model ON agent_session TYPE string;",
            "DEFINE FIELD status ON agent_session TYPE string;",
            "DEFINE FIELD title ON agent_session TYPE string;",
            "DEFINE FIELD created_ms ON agent_session TYPE int;",
            "DEFINE FIELD last_activity_ms ON agent_session TYPE int;",
            "DEFINE FIELD event_cursor ON agent_session TYPE int;",
            "DEFINE INDEX agent_session_sid ON agent_session FIELDS sid UNIQUE;",
            "DEFINE INDEX agent_session_request ON agent_session FIELDS owner_principal, client_request_id UNIQUE;",
            "DEFINE TABLE execution_attempt SCHEMAFULL;",
            "DEFINE FIELD attempt_id ON execution_attempt TYPE string ASSERT $value != '';",
            "DEFINE FIELD sid ON execution_attempt TYPE string ASSERT $value != '';",
            "DEFINE FIELD attempt_no ON execution_attempt TYPE int;",
            "DEFINE FIELD executor_session_id ON execution_attempt TYPE string;",
            "DEFINE FIELD command_id ON execution_attempt TYPE string;",
            "DEFINE FIELD client_request_id ON execution_attempt TYPE string;",
            "DEFINE FIELD prompt ON execution_attempt TYPE string;",
            "DEFINE FIELD phase ON execution_attempt TYPE string;",
            "DEFINE FIELD native_session_id ON execution_attempt TYPE string;",
            "DEFINE FIELD started_ms ON execution_attempt TYPE int;",
            "DEFINE FIELD ended_ms ON execution_attempt TYPE int;",
            "DEFINE FIELD last_seq ON execution_attempt TYPE int;",
            "DEFINE FIELD output ON execution_attempt TYPE string;",
            "DEFINE FIELD output_truncated ON execution_attempt TYPE bool;",
            "DEFINE FIELD exit_json ON execution_attempt TYPE string;",
            "DEFINE FIELD report_json ON execution_attempt TYPE string;",
            "DEFINE FIELD spawn_count ON execution_attempt TYPE int;",
            "DEFINE INDEX execution_attempt_id ON execution_attempt FIELDS attempt_id UNIQUE;",
            "DEFINE INDEX execution_attempt_no ON execution_attempt FIELDS sid, attempt_no UNIQUE;",
            "DEFINE INDEX execution_attempt_request ON execution_attempt FIELDS sid, client_request_id UNIQUE;",
        ];
        self.define(2, &statements.map(String::from)).await?;
        self.record_version(2).await
    }

    /// Schema version 3 (E03.07). Additive: work context on the session, baseline + evidence on
    /// the attempt. Existing rows read back as empty strings.
    pub async fn migrate_v3(&self) -> Result<(), String> {
        let statements = [
            "DEFINE FIELD work_context_json ON agent_session TYPE option<string>;",
            "DEFINE FIELD baseline_json ON execution_attempt TYPE option<string>;",
            "DEFINE FIELD evidence_json ON execution_attempt TYPE option<string>;",
        ];
        self.define(3, &statements.map(String::from)).await?;
        self.record_version(3).await
    }

    /// Schema version 4 (E04.01, additive and idempotent). Adds the registry identity /
    /// connection / revision fields, the Executor ledger epoch on attempts, database-level value
    /// constraints on state columns, and the `session_active_attempt` claim table, then
    /// backfills E03 rows in place (no row is rewritten destructively).
    pub async fn migrate_v4(&self) -> Result<(), String> {
        let states = quoted(EXECUTION_STATES.iter().map(|s| s.as_str()));
        let phases = quoted(ATTEMPT_PHASES.iter().map(|p| p.as_str()));
        let statements: Vec<String> = vec![
            "DEFINE FIELD profile_principal ON agent_session TYPE option<string>;".into(),
            "DEFINE FIELD profile_revision ON agent_session TYPE option<int>;".into(),
            "DEFINE FIELD connection_state ON agent_session TYPE option<string>;".into(),
            "DEFINE FIELD last_observed_ms ON agent_session TYPE option<int>;".into(),
            "DEFINE FIELD registry_rev ON agent_session TYPE option<int>;".into(),
            "DEFINE FIELD executor_epoch ON execution_attempt TYPE option<int>;".into(),
            format!(
                "DEFINE FIELD OVERWRITE status ON agent_session TYPE string \
                 ASSERT $value IN [{states}];"
            ),
            format!(
                "DEFINE FIELD OVERWRITE phase ON execution_attempt TYPE string \
                 ASSERT $value IN [{phases}];"
            ),
            "DEFINE TABLE session_active_attempt SCHEMAFULL;".into(),
            "DEFINE FIELD sid ON session_active_attempt TYPE string ASSERT $value != '';".into(),
            "DEFINE FIELD attempt_id ON session_active_attempt TYPE string ASSERT $value != '';"
                .into(),
            "DEFINE FIELD attempt_no ON session_active_attempt TYPE int;".into(),
            "DEFINE FIELD claimed_ms ON session_active_attempt TYPE int;".into(),
            "DEFINE INDEX session_active_attempt_sid ON session_active_attempt FIELDS sid UNIQUE;"
                .into(),
            "DEFINE INDEX session_active_attempt_attempt ON session_active_attempt \
             FIELDS attempt_id UNIQUE;"
                .into(),
        ];
        self.define(4, &statements).await?;

        // Backfill 1: registry revision / connection / observation for E03 rows.
        self.client
            .query(
                "UPDATE agent_session SET registry_rev = 1, last_observed_ms = 0, \
                 connection_state = IF status IN ['created','completed','failed','cancelled','cancel_unverified'] \
                 THEN 'none' ELSE 'unknown' END WHERE registry_rev IS NONE RETURN NONE;",
            )
            .run_within(MIGRATION_DEADLINE)
            .await
            .map_err(|e| format!("schema v4 backfill (registry): {e}"))?;

        // Backfill 2: profile identity from the E03.07 work context (empty when none was kept).
        #[derive(Debug, SurrealValue)]
        struct WorkCtxRow {
            sid: String,
            wc: String,
        }
        let mut resp = self
            .client
            .query(
                "SELECT sid, work_context_json ?? '' AS wc FROM agent_session \
                 WHERE profile_principal IS NONE;",
            )
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let rows: Vec<WorkCtxRow> = resp.take(0).map_err(DbError::from)?;
        for row in rows {
            let ctx: serde_json::Value =
                serde_json::from_str(&row.wc).unwrap_or(serde_json::Value::Null);
            let principal = ctx
                .pointer("/agent_profile/principal")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let revision = ctx
                .pointer("/agent_profile/revision")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let written = self
                .client
                .query(
                    "UPDATE agent_session SET profile_principal=$p, profile_revision=$r \
                     WHERE sid=$sid;",
                )
                .bind(("p", principal))
                .bind(("r", revision))
                .bind(("sid", row.sid.clone()))
                .run()
                .await;
            self.row_done(&row.sid, "", written.map(drop)).await?;
        }

        // Backfill 3: an E03 attempt that has not ended holds the session's active claim. The
        // phase decides: `ended_ms = 0` on a COMPLETED row is a damaged timestamp, not a running
        // attempt, and must not produce a claim (R2C F7).
        // Once v4 has been applied, a missing claim is damage and is recorded as such. (Rows whose
        // end time v5 reset were recorded there, and get their claim there.)
        let damaged = self.version_recorded(4).await?;
        self.claim_unresolved(
            "AND ended_ms = 0 AND legacy_ended_ms IS NONE ORDER BY sid ASC, attempt_no ASC",
            damaged,
        )
        .await?;
        self.record_version(4).await
    }

    /// Give each session without a claim the first of its unresolved attempts, in the given order.
    async fn claim_unresolved(&self, filter_and_order: &str, record: bool) -> Result<(), DbError> {
        let sessions = self.session_ids().await?;
        let claims = self.all_claims().await?;
        let mut claimed: HashSet<String> = claims.iter().map(|c| c.sid.clone()).collect();
        // A claim of another session that points here occupies this attempt's unique slot.
        let taken: HashSet<String> = claims.into_iter().map(|c| c.attempt_id).collect();
        for row in self.unresolved_rows(filter_and_order).await? {
            // An attempt without a session can block nothing; v7 reports it.
            if !sessions.contains(&row.sid)
                || claimed.contains(&row.sid)
                || taken.contains(&row.attempt_id)
            {
                continue;
            }
            const CLAIM: &str = "CREATE session_active_attempt SET sid=$sid, attempt_id=$aid, \
                 attempt_no=$no, claimed_ms=$now;";
            let query = if record {
                self.repair(
                    CLAIM,
                    &Finding {
                        sid: &row.sid,
                        attempt_id: &row.attempt_id,
                        code: "claim_restored",
                        detail: format!(
                            "the attempt is unresolved ({}) but nothing held the session; it \
                             holds the claim again",
                            row.phase
                        ),
                    },
                )
            } else {
                self.client.query(CLAIM)
            };
            let written = query
                .bind(("sid", row.sid.clone()))
                .bind(("aid", row.attempt_id.clone()))
                .bind(("no", row.attempt_no))
                .bind(("now", now()))
                .run()
                .await;
            self.row_done(&row.sid, &row.attempt_id, written.map(drop))
                .await?;
            claimed.insert(row.sid);
        }
        Ok(())
    }

    async fn unresolved_rows(&self, filter_and_order: &str) -> Result<Vec<AttemptRow>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT attempt_id, sid, attempt_no, phase, ended_ms FROM execution_attempt \
                 WHERE phase NOT IN [{ENDED_PHASES}] {filter_and_order};"
            ))
            .run_within(MIGRATION_DEADLINE)
            .await?;
        Ok(resp.take(0)?)
    }

    async fn session_ids(&self) -> Result<HashSet<String>, DbError> {
        let mut resp = self
            .client
            .query("SELECT VALUE sid FROM agent_session;")
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let sids: Vec<String> = resp.take(0)?;
        Ok(sids.into_iter().collect())
    }

    async fn all_claims(&self) -> Result<Vec<ActiveClaim>, DbError> {
        let mut resp = self
            .client
            .query("SELECT sid, attempt_id, attempt_no, claimed_ms FROM session_active_attempt;")
            .run_within(MIGRATION_DEADLINE)
            .await?;
        Ok(resp.take(0)?)
    }

    /// Schema version 5 (R2A, additive and idempotent). The phase, not `ended_ms`, decides whether
    /// an attempt is unresolved, so this step:
    ///   * clears a contradictory `ended_ms` on unresolved attempts, keeping the old value in
    ///     `legacy_ended_ms` (no history is deleted);
    ///   * gives every session's latest unresolved attempt the active claim when the session has
    ///     none (a legacy `CANCEL_UNVERIFIED` was "ended" in E03 and lost its claim);
    ///   * releases a claim whose own attempt has demonstrably ended (phase COMPLETED / FAILED /
    ///     CANCELLED);
    ///   * NEVER guesses a process is dead, never swaps a claim to another attempt and never
    ///     deletes an attempt: contradictions stay blocking and are written to
    ///     `registry_diagnostic` with a code and detail.
    pub async fn migrate_v5(&self) -> Result<(), String> {
        let mut statements =
            vec!["DEFINE FIELD legacy_ended_ms ON execution_attempt TYPE option<int>;".to_string()];
        statements.extend(diagnostic_schema());
        self.define(5, &statements).await?;

        for row in self.unresolved_rows("AND ended_ms > 0").await? {
            let code = if row.phase == AttemptPhase::CancelUnverified.as_str() {
                "legacy_cancel_unverified_ended_reset"
            } else {
                "contradictory_final_info_reset"
            };
            let finding = Finding {
                sid: &row.sid,
                attempt_id: &row.attempt_id,
                code,
                detail: format!(
                    "phase {} is unresolved but ended_ms={} was set; the old value is kept in \
                     legacy_ended_ms and the attempt stays unresolved",
                    row.phase, row.ended_ms
                ),
            };
            let written = self
                .repair(
                    "UPDATE execution_attempt SET legacy_ended_ms = $old, ended_ms = 0 \
                     WHERE attempt_id=$aid AND ended_ms > 0;",
                    &finding,
                )
                .bind(("old", row.ended_ms))
                .bind(("aid", row.attempt_id.clone()))
                .run()
                .await;
            self.row_done(&row.sid, &row.attempt_id, written.map(drop))
                .await?;
        }

        // Latest first, so the claim goes to the newest unresolved attempt of a session.
        let order = "ORDER BY sid ASC, attempt_no DESC";
        self.claim_unresolved(order, false).await?;

        let claims = self.all_claims().await?;
        let holder: HashMap<&str, &str> = claims
            .iter()
            .map(|c| (c.sid.as_str(), c.attempt_id.as_str()))
            .collect();
        for row in self.unresolved_rows(order).await? {
            let Some(claimed) = holder
                .get(row.sid.as_str())
                .filter(|claimed| **claimed != row.attempt_id)
            else {
                continue;
            };
            self.record(&Finding {
                sid: &row.sid,
                attempt_id: &row.attempt_id,
                code: "unresolved_attempt_without_claim",
                detail: format!(
                    "attempt {} is unresolved ({}) but the active claim points to {claimed}; the \
                     claim was left as is and the session stays blocked",
                    row.attempt_id, row.phase
                ),
            })
            .await?;
        }

        for c in &claims {
            let finding = |code, detail| Finding {
                sid: &c.sid,
                attempt_id: &c.attempt_id,
                code,
                detail,
            };
            match self.get_attempt(&c.attempt_id).await? {
                None => {
                    self.record(&finding(
                        "orphan_claim",
                        "claim points at a missing attempt; kept, the session stays blocked".into(),
                    ))
                    .await?;
                }
                // The end of another session's attempt says nothing about this session (R2C F7).
                Some(a) if a.sid != c.sid => {
                    self.record(&finding(
                        "foreign_claim",
                        format!(
                            "the active claim points at an attempt of session {}; kept, the \
                             session stays blocked",
                            a.sid
                        ),
                    ))
                    .await?;
                }
                Some(a) if a.attempt_phase().is_ended() => {
                    let written = self
                        .repair(
                            &format!(
                                "DELETE session_active_attempt WHERE sid=$sid AND attempt_id=$aid \
                                 AND (SELECT VALUE phase FROM execution_attempt \
                                      WHERE attempt_id=$aid)[0] IN [{ENDED_PHASES}];"
                            ),
                            &finding(
                                "stale_claim_released",
                                format!("claim pointed at ended attempt (phase {})", a.phase),
                            ),
                        )
                        .bind(("sid", c.sid.clone()))
                        .bind(("aid", c.attempt_id.clone()))
                        .run()
                        .await;
                    self.row_done(&c.sid, &c.attempt_id, written.map(drop))
                        .await?;
                }
                Some(_) => {}
            }
        }
        self.record_version(5).await
    }

    /// Schema version 6 (R2B, additive and idempotent). Adds the Executor instance binding; older
    /// attempts keep it unset (= unknown). Then resynchronises sessions whose stored state
    /// contradicts the attempt they speak for — the partial updates that were possible while
    /// session and attempt were written separately. Attempts and claims are never changed here.
    pub async fn migrate_v6(&self) -> Result<(), String> {
        self.define(
            6,
            &[
                "DEFINE FIELD executor_instance_id ON execution_attempt TYPE option<string>;"
                    .into(),
            ],
        )
        .await?;
        for sid in self.session_ids().await? {
            match self.resync_session(&sid).await {
                Ok(()) => {}
                Err(e @ (RegistryError::Unavailable(_) | RegistryError::Timeout(_))) => {
                    return Err(format!("schema v6 resync {sid}: {e}"));
                }
                Err(e) => self.row_failed(&sid, "", &e.to_string()).await?,
            }
        }
        self.record_version(6).await
    }

    /// Schema version 7, first half (R2C F7): runs before v4. A status or phase outside the state
    /// machine cannot be interpreted, so it becomes `unknown` / `UNKNOWN` — unresolved, hence
    /// blocking until there is evidence — and the original value is kept next to it.
    async fn quarantine_unknown_values(&self) -> Result<(), String> {
        let mut statements = vec![
            "DEFINE FIELD legacy_status ON agent_session TYPE option<string>;".to_string(),
            "DEFINE FIELD legacy_phase ON execution_attempt TYPE option<string>;".to_string(),
            // Read by the statements below; v4 defines the same field.
            "DEFINE FIELD registry_rev ON agent_session TYPE option<int>;".to_string(),
        ];
        statements.extend(diagnostic_schema());
        self.define(7, &statements).await?;

        #[derive(Debug, SurrealValue)]
        struct Row {
            sid: String,
            attempt_id: String,
            old: String,
        }
        let states = quoted(EXECUTION_STATES.iter().map(|s| s.as_str()));
        let phases = quoted(ATTEMPT_PHASES.iter().map(|p| p.as_str()));
        for (select, update, code) in [
            (
                format!(
                    "SELECT sid, attempt_id, phase AS old FROM execution_attempt \
                     WHERE phase NOT IN [{phases}];"
                ),
                "UPDATE execution_attempt SET legacy_phase = $old, phase = 'UNKNOWN' \
                 WHERE sid = $row_sid AND attempt_id = $row_aid AND phase = $old;",
                "unrecognised_phase",
            ),
            (
                format!(
                    "SELECT sid, '' AS attempt_id, status AS old FROM agent_session \
                     WHERE status NOT IN [{states}];"
                ),
                "UPDATE agent_session SET legacy_status = $old, status = 'unknown', \
                 registry_rev = IF registry_rev IS NONE THEN NONE ELSE registry_rev + 1 END \
                 WHERE sid = $row_sid AND status = $old;",
                "unrecognised_status",
            ),
        ] {
            let mut resp = self
                .client
                .query(select)
                .run_within(MIGRATION_DEADLINE)
                .await?;
            let rows: Vec<Row> = resp.take(0).map_err(DbError::from)?;
            for row in rows {
                let finding = Finding {
                    sid: &row.sid,
                    attempt_id: &row.attempt_id,
                    code,
                    detail: format!(
                        "stored value '{}' is not part of the state machine; it is read as \
                         unknown and kept in the legacy column",
                        row.old
                    ),
                };
                let written = self
                    .repair(update, &finding)
                    .bind(("row_sid", row.sid.clone()))
                    .bind(("row_aid", row.attempt_id.clone()))
                    .bind(("old", row.old.clone()))
                    .run()
                    .await;
                self.row_done(&row.sid, &row.attempt_id, written.map(drop))
                    .await?;
            }
        }
        Ok(())
    }

    /// Schema version 7 (R2C, additive and idempotent): the request digest (F6), and the findings
    /// about rows that nothing can repair but that must not go unnoticed (F7).
    pub async fn migrate_v7(&self) -> Result<(), String> {
        self.define(
            7,
            &["DEFINE FIELD request_digest ON agent_session TYPE option<string>;".into()],
        )
        .await?;
        let mut resp = self
            .client
            .query(
                "SELECT attempt_id, sid, attempt_no, phase, ended_ms FROM execution_attempt \
                 ORDER BY sid ASC, attempt_no ASC;",
            )
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let attempts: Vec<AttemptRow> = resp.take(0).map_err(DbError::from)?;
        let sessions = self.session_ids().await?;
        let claims = self.all_claims().await?;
        for finding in audit(&sessions, &attempts, &claims) {
            self.record(&finding).await?;
        }
        self.record_version(7).await?;
        self.log_findings().await
    }

    /// One line for the operator: findings also exist for rows no session page can show.
    async fn log_findings(&self) -> Result<(), String> {
        let mut resp = self
            .client
            .query("SELECT VALUE code FROM registry_diagnostic;")
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let codes: Vec<String> = resp.take(0).map_err(DbError::from)?;
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for code in codes {
            *count.entry(code).or_default() += 1;
        }
        if !count.is_empty() {
            eprintln!("[agent-hq-server] registry_diagnostic holds findings: {count:?}");
        }
        Ok(())
    }

    /// Bring one session's state back to the projection of its attempt, with a diagnostic.
    async fn resync_session(&self, sid: &str) -> Result<(), RegistryError> {
        retrying(|| async {
            let Some(agg) = self.load_aggregate(sid).await? else {
                return Ok(());
            };
            let Some(cur) = agg.current() else {
                return Ok(());
            };
            let phase = cur.attempt_phase();
            let (from, to) = (
                agg.session.execution_state(),
                ExecutionState::for_phase(phase),
            );
            // A registered, not yet dispatched session is `created` by design.
            let fresh = from == ExecutionState::Created && phase == AttemptPhase::Requested;
            if from == to || fresh {
                return Ok(());
            }
            self.repair(
                SESSION_GUARD,
                &Finding {
                    sid,
                    attempt_id: &cur.attempt_id,
                    code: "session_state_resynced",
                    detail: format!("session was {from} while its attempt is {phase}; now {to}"),
                },
            )
            .bind(agg.session_vars(Some(to), &SessionFacts::NONE))
            .run()
            .await?;
            Ok(())
        })
        .await
    }

    /// A repair and its diagnostic in one transaction; the caller binds the repair's parameters.
    fn repair(&self, sql: &str, f: &Finding<'_>) -> Query<'_, Any> {
        let about = if f.attempt_id.is_empty() {
            f.sid
        } else {
            f.attempt_id
        };
        self.client
            .query(format!(
                "BEGIN TRANSACTION; {sql} {DIAGNOSTIC} COMMIT TRANSACTION;"
            ))
            .bind(("diag_id", format!("{}:{about}", f.code)))
            .bind(("diag_sid", f.sid.to_string()))
            .bind(("diag_attempt", f.attempt_id.to_string()))
            .bind(("diag_code", f.code.to_string()))
            .bind(("diag_detail", f.detail.clone()))
            .bind(("diag_now", now()))
    }

    /// Record a finding that needs no repair.
    async fn record(&self, f: &Finding<'_>) -> Result<(), DbError> {
        self.repair("", f).run().await.map(drop)
    }

    /// Settle the write of one row: only a database that does not answer stops the start.
    async fn row_done(
        &self,
        sid: &str,
        attempt_id: &str,
        result: Result<(), DbError>,
    ) -> Result<(), DbError> {
        match result {
            Err(e) if !matches!(e.fault, DbFault::Unavailable | DbFault::Timeout) => {
                self.row_failed(sid, attempt_id, &e.message).await
            }
            other => other,
        }
    }

    /// A row the database refuses to change is left alone, with whatever blocks it, and recorded.
    async fn row_failed(&self, sid: &str, attempt_id: &str, why: &str) -> Result<(), DbError> {
        eprintln!("[agent-hq-server] registry row {sid} {attempt_id} not migrated: {why}");
        self.record(&Finding {
            sid,
            attempt_id,
            code: "row_not_migrated",
            detail: why.to_string(),
        })
        .await
    }
}

fn diagnostic_schema() -> Vec<String> {
    [
        "DEFINE TABLE registry_diagnostic SCHEMAFULL;",
        "DEFINE FIELD diag_id ON registry_diagnostic TYPE string ASSERT $value != '';",
        "DEFINE FIELD sid ON registry_diagnostic TYPE string;",
        "DEFINE FIELD attempt_id ON registry_diagnostic TYPE string;",
        "DEFINE FIELD code ON registry_diagnostic TYPE string;",
        "DEFINE FIELD detail ON registry_diagnostic TYPE string;",
        "DEFINE FIELD created_ms ON registry_diagnostic TYPE int;",
        "DEFINE INDEX registry_diagnostic_id ON registry_diagnostic FIELDS diag_id UNIQUE;",
    ]
    .map(String::from)
    .to_vec()
}

/// Contradictions that are only reported: nothing in the data says how to repair them.
fn audit<'a>(
    sessions: &'a HashSet<String>,
    attempts: &'a [AttemptRow],
    claims: &'a [ActiveClaim],
) -> Vec<Finding<'a>> {
    let mut out = Vec::new();
    let with_claim: HashSet<&str> = claims.iter().map(|c| c.sid.as_str()).collect();
    let with_attempt: HashSet<&str> = attempts.iter().map(|a| a.sid.as_str()).collect();
    for a in attempts {
        let ended = AttemptPhase::from_executor(&a.phase).is_ended();
        let mut add = |code, detail: &str| {
            out.push(Finding {
                sid: &a.sid,
                attempt_id: &a.attempt_id,
                code,
                detail: detail.to_string(),
            });
        };
        if !sessions.contains(&a.sid) {
            add(
                "orphan_attempt",
                "the session of this attempt does not exist; kept, it can neither be shown nor \
                 dispatched",
            );
        } else if !ended && !with_claim.contains(a.sid.as_str()) {
            add(
                "unresolved_attempt_without_claim",
                "the attempt is unresolved and no claim could be created for it; the session \
                 stays blocked by the phase",
            );
        }
        if ended && a.ended_ms <= 0 {
            add(
                "ended_without_time",
                "the phase is final but no end time was recorded; the time is unknown and is not \
                 invented",
            );
        }
    }
    let mut empty: Vec<&String> = sessions
        .iter()
        .filter(|s| !with_attempt.contains(s.as_str()))
        .collect();
    empty.sort();
    for sid in empty {
        out.push(Finding {
            sid,
            attempt_id: "",
            code: "session_without_attempt",
            detail: "the session has no attempt; it accepts no new instruction".into(),
        });
    }
    out
}
