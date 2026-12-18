//! E03 session persistence (SurrealDB, schema versions 2 and 3, additive).
//!
//! Identity separation (AHQ-E03 §T3):
//!   Agent Profile  != Agent HQ session (`agent_session.sid`)
//!                  != native OpenCode session (`native_session_id`, observed from the runtime)
//!                  != execution attempt (`execution_attempt`, one Executor spawn each).
//! Nothing here is invented: native id / model stay empty (=> UNVERIFIED / unknown) until the
//! runtime reports them; phases come from the Executor, never from the browser.

use crate::journal::Journal;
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
}

const SESSION_COLS: &str =
    "sid, owner_principal, client_request_id, workspace_id, workspace_name, \
    runtime, native_session_id, model, status, title, created_ms, last_activity_ms, event_cursor, \
    work_context_json ?? '' AS work_context_json";
const ATTEMPT_COLS: &str = "attempt_id, sid, attempt_no, executor_session_id, command_id, \
    client_request_id, prompt, phase, native_session_id, started_ms, ended_ms, last_seq, output, \
    output_truncated, exit_json, report_json, spawn_count, baseline_json ?? '' AS baseline_json, \
    evidence_json ?? '' AS evidence_json";

pub const TERMINAL_PHASES: [&str; 3] = ["COMPLETED", "FAILED", "CANCELLED"];

pub fn is_terminal_phase(phase: &str) -> bool {
    TERMINAL_PHASES.contains(&phase) || phase.starts_with("Escaped") || phase.starts_with("Failed")
}

impl Journal {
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
        for sql in statements {
            match self.exec(sql).await {
                Ok(()) => {}
                Err(err) if err.contains("already exists") || err.contains("already contains") => {}
                Err(err) => return Err(format!("schema v2 statement failed ({sql}): {err}")),
            }
        }
        let resp = self
            .client
            .query("SELECT version FROM schema_version WHERE version = 2;")
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        #[derive(Debug, SurrealValue)]
        struct VersionRow {
            version: i64,
        }
        let rows: Vec<VersionRow> = resp.take(0).map_err(|e| e.to_string())?;
        if rows.is_empty() {
            self.exec(&format!(
                "CREATE schema_version SET version=2, applied_ms={};",
                crate::events::now_ms()
            ))
            .await?;
        }
        Ok(())
    }

    /// Schema version 3 (E03.07). Additive: work context on the session, baseline + evidence on
    /// the attempt. Existing rows read back as empty strings.
    pub async fn migrate_v3(&self) -> Result<(), String> {
        let statements = [
            "DEFINE FIELD work_context_json ON agent_session TYPE option<string>;",
            "DEFINE FIELD baseline_json ON execution_attempt TYPE option<string>;",
            "DEFINE FIELD evidence_json ON execution_attempt TYPE option<string>;",
        ];
        for sql in statements {
            match self.exec(sql).await {
                Ok(()) => {}
                Err(err) if err.contains("already exists") || err.contains("already contains") => {}
                Err(err) => return Err(format!("schema v3 statement failed ({sql}): {err}")),
            }
        }
        let resp = self
            .client
            .query("SELECT version FROM schema_version WHERE version = 3;")
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        #[derive(Debug, SurrealValue)]
        struct VersionRow {
            version: i64,
        }
        let rows: Vec<VersionRow> = resp.take(0).map_err(|e| e.to_string())?;
        if rows.is_empty() {
            self.exec(&format!(
                "CREATE schema_version SET version=3, applied_ms={};",
                crate::events::now_ms()
            ))
            .await?;
        }
        Ok(())
    }

    pub async fn set_work_context(&self, sid: &str, json: &str) -> Result<(), String> {
        let resp = self
            .client
            .query("UPDATE agent_session SET work_context_json=$j WHERE sid=$sid RETURN AFTER;")
            .bind(("j", json.to_string()))
            .bind(("sid", sid.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn set_attempt_baseline(&self, attempt_id: &str, json: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE execution_attempt SET baseline_json=$j WHERE attempt_id=$aid RETURN AFTER;",
            )
            .bind(("j", json.to_string()))
            .bind(("aid", attempt_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn set_attempt_evidence(&self, attempt_id: &str, json: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE execution_attempt SET evidence_json=$j WHERE attempt_id=$aid RETURN AFTER;",
            )
            .bind(("j", json.to_string()))
            .bind(("aid", attempt_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_agent_session(
        &self,
        sid: &str,
        owner: &str,
        client_request_id: &str,
        workspace_id: &str,
        workspace_name: &str,
        title: &str,
    ) -> Result<(), String> {
        let now = crate::events::now_ms() as i64;
        let resp = self
            .client
            .query(
                "CREATE agent_session SET sid=$sid, owner_principal=$owner, \
                 client_request_id=$crid, workspace_id=$wid, workspace_name=$wname, \
                 runtime='opencode', native_session_id='', model='', status='created', \
                 title=$title, created_ms=$now, last_activity_ms=$now, event_cursor=0 RETURN AFTER;",
            )
            .bind(("sid", sid.to_string()))
            .bind(("owner", owner.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .bind(("wid", workspace_id.to_string()))
            .bind(("wname", workspace_name.to_string()))
            .bind(("title", title.to_string()))
            .bind(("now", now))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_agent_session(&self, sid: &str) -> Result<Option<AgentSessionOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session WHERE sid=$sid;"
            ))
            .bind(("sid", sid.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AgentSessionOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn find_agent_session_by_request(
        &self,
        owner: &str,
        client_request_id: &str,
    ) -> Result<Option<AgentSessionOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session \
                 WHERE owner_principal=$owner AND client_request_id=$crid;"
            ))
            .bind(("owner", owner.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AgentSessionOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn list_agent_sessions(&self, owner: &str) -> Result<Vec<AgentSessionOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {SESSION_COLS} FROM agent_session WHERE owner_principal=$owner \
                 ORDER BY created_ms DESC;"
            ))
            .bind(("owner", owner.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AgentSessionOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// Update the session summary. `native` and `model` only ever move from empty to an
    /// observed value (never overwritten by an empty string).
    pub async fn update_agent_session(
        &self,
        sid: &str,
        status: &str,
        native_session_id: &str,
        model: &str,
        event_cursor: i64,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE agent_session SET status=$status, last_activity_ms=$now, \
                 native_session_id = IF $native != '' AND native_session_id = '' THEN $native ELSE native_session_id END, \
                 model = IF $model != '' AND model = '' THEN $model ELSE model END, \
                 event_cursor = IF $cursor > event_cursor THEN $cursor ELSE event_cursor END \
                 WHERE sid=$sid RETURN AFTER;",
            )
            .bind(("status", status.to_string()))
            .bind(("now", crate::events::now_ms() as i64))
            .bind(("native", native_session_id.to_string()))
            .bind(("model", model.to_string()))
            .bind(("cursor", event_cursor))
            .bind(("sid", sid.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_attempt(
        &self,
        attempt_id: &str,
        sid: &str,
        attempt_no: i64,
        command_id: &str,
        client_request_id: &str,
        prompt: &str,
        native_session_id: &str,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "CREATE execution_attempt SET attempt_id=$aid, sid=$sid, attempt_no=$no, \
                 executor_session_id='', command_id=$cmd, client_request_id=$crid, prompt=$prompt, \
                 phase='REQUESTED', native_session_id=$native, started_ms=$now, ended_ms=0, \
                 last_seq=0, output='', output_truncated=false, exit_json='', report_json='', \
                 spawn_count=0 RETURN AFTER;",
            )
            .bind(("aid", attempt_id.to_string()))
            .bind(("sid", sid.to_string()))
            .bind(("no", attempt_no))
            .bind(("cmd", command_id.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .bind(("prompt", prompt.to_string()))
            .bind(("native", native_session_id.to_string()))
            .bind(("now", crate::events::now_ms() as i64))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn list_attempts(&self, sid: &str) -> Result<Vec<AttemptOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt WHERE sid=$sid ORDER BY attempt_no ASC;"
            ))
            .bind(("sid", sid.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AttemptOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub async fn find_attempt_by_request(
        &self,
        sid: &str,
        client_request_id: &str,
    ) -> Result<Option<AttemptOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt \
                 WHERE sid=$sid AND client_request_id=$crid;"
            ))
            .bind(("sid", sid.to_string()))
            .bind(("crid", client_request_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AttemptOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    /// Attempts whose phase is not terminal (used for CP-restart reconciliation).
    pub async fn list_open_attempts(&self) -> Result<Vec<AttemptOut>, String> {
        let resp = self
            .client
            .query(format!(
                "SELECT {ATTEMPT_COLS} FROM execution_attempt \
                 WHERE phase NOT IN ['COMPLETED','FAILED','CANCELLED'] AND ended_ms = 0;"
            ))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<AttemptOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// Record the Executor session id + spawn evidence right after a successful dispatch.
    pub async fn attempt_mark_dispatched(
        &self,
        attempt_id: &str,
        executor_session_id: &str,
        spawn_count: i64,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE execution_attempt SET executor_session_id=$esid, phase='EXECUTING', \
                 spawn_count=$sc WHERE attempt_id=$aid RETURN AFTER;",
            )
            .bind(("esid", executor_session_id.to_string()))
            .bind(("sc", spawn_count))
            .bind(("aid", attempt_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Persist what the Executor reported. `output` is only written when non-empty
    /// (terminal assembly); `ended_ms` is set exactly once when the phase is terminal.
    #[allow(clippy::too_many_arguments)]
    pub async fn attempt_update(
        &self,
        attempt_id: &str,
        phase: &str,
        native_session_id: &str,
        last_seq: i64,
        terminal: bool,
        output: &str,
        output_truncated: bool,
        exit_json: &str,
        report_json: &str,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE execution_attempt SET phase=$phase, \
                 native_session_id = IF $native != '' THEN $native ELSE native_session_id END, \
                 last_seq = IF $seq > last_seq THEN $seq ELSE last_seq END, \
                 ended_ms = IF $terminal AND ended_ms = 0 THEN $now ELSE ended_ms END, \
                 output = IF $output != '' THEN $output ELSE output END, \
                 output_truncated = IF $output != '' THEN $trunc ELSE output_truncated END, \
                 exit_json = IF $exit != '' THEN $exit ELSE exit_json END, \
                 report_json = IF $report != '' THEN $report ELSE report_json END \
                 WHERE attempt_id=$aid RETURN AFTER;",
            )
            .bind(("phase", phase.to_string()))
            .bind(("native", native_session_id.to_string()))
            .bind(("seq", last_seq))
            .bind(("terminal", terminal))
            .bind(("now", crate::events::now_ms() as i64))
            .bind(("output", output.to_string()))
            .bind(("trunc", output_truncated))
            .bind(("exit", exit_json.to_string()))
            .bind(("report", report_json.to_string()))
            .bind(("aid", attempt_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }
}
