//! POC07.1 SurrealDB journal (CP side).
//!
//! Stores command intents (durable before dispatch) and a mirror of
//! durable-class events. The Executor ledger remains the dispatch
//! authority; this journal is the CP-side durable record used for
//! uncertain-command reconciliation and post-restart ownership /
//! revocation lookups. SurrealDB server 4.0.2 + Rust SDK 4.1.0
//! (the POC02.2-proven pairing). No Live Queries are used.

use crate::events::EventEnvelope;
use std::time::Duration;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

pub type JournalClient = Surreal<Any>;

#[derive(Debug)]
pub struct Journal {
    pub(crate) client: JournalClient,
}

#[derive(Debug, SurrealValue)]
pub struct IntentOut {
    pub command_id: String,
    pub principal: String,
    pub session_id: String,
    pub payload_hash: String,
    pub state: String,
    pub permission_revision: i64,
    pub revoked: bool,
}

#[derive(Debug, SurrealValue)]
pub struct DurableEventOut {
    pub event_id: String,
    pub stream_id: String,
    pub stream_seq: i64,
    pub generation: i64,
    pub event_type: String,
    pub durability: String,
    pub payload_json: String,
    pub received_at_ms: i64,
}

impl Journal {
    pub async fn connect(
        url: &str,
        ns: &str,
        db: &str,
        user: &str,
        pass: &str,
    ) -> Result<Self, String> {
        let mut last_err = String::new();
        for _ in 0..50 {
            match Self::try_connect(url, ns, db, user, pass).await {
                Ok(journal) => return Ok(journal),
                Err(err) => {
                    last_err = err;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
        Err(format!("journal connect failed after retries: {last_err}"))
    }

    async fn try_connect(
        url: &str,
        ns: &str,
        db: &str,
        user: &str,
        pass: &str,
    ) -> Result<Self, String> {
        let client = Surreal::<Any>::init();
        client
            .connect(url)
            .await
            .map_err(|e| format!("surreal connect: {e}"))?;
        client
            .signin(Root {
                username: user.to_string(),
                password: pass.to_string(),
            })
            .await
            .map_err(|e| format!("surreal signin: {e}"))?;
        client
            .use_ns(ns.to_string())
            .use_db(db.to_string())
            .await
            .map_err(|e| format!("surreal use_ns/use_db: {e}"))?;
        Ok(Journal { client })
    }

    pub(crate) async fn exec(&self, sql: &str) -> Result<(), String> {
        let resp = self.client.query(sql).await.map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn ensure_schema(&self) -> Result<(), String> {
        let statements = [
            "DEFINE TABLE command_intent SCHEMAFULL;",
            "DEFINE FIELD command_id ON command_intent TYPE string ASSERT $value != '';",
            "DEFINE FIELD principal ON command_intent TYPE string ASSERT $value != '';",
            "DEFINE FIELD session_id ON command_intent TYPE string;",
            "DEFINE FIELD payload_hash ON command_intent TYPE string ASSERT $value != '';",
            "DEFINE FIELD state ON command_intent TYPE string ASSERT $value != '';",
            "DEFINE FIELD permission_revision ON command_intent TYPE int;",
            "DEFINE FIELD revoked ON command_intent TYPE bool;",
            "DEFINE INDEX command_intent_id ON command_intent FIELDS command_id UNIQUE;",
            "DEFINE TABLE durable_event SCHEMAFULL;",
            "DEFINE FIELD event_id ON durable_event TYPE string ASSERT $value != '';",
            "DEFINE FIELD stream_id ON durable_event TYPE string ASSERT $value != '';",
            "DEFINE FIELD stream_seq ON durable_event TYPE int;",
            "DEFINE FIELD generation ON durable_event TYPE int;",
            "DEFINE FIELD event_type ON durable_event TYPE string ASSERT $value != '';",
            "DEFINE FIELD durability ON durable_event TYPE string ASSERT $value != '';",
            "DEFINE FIELD payload_json ON durable_event TYPE string;",
            "DEFINE FIELD received_at_ms ON durable_event TYPE int;",
            "DEFINE INDEX durable_event_id ON durable_event FIELDS event_id UNIQUE;",
            "DEFINE INDEX durable_event_stream_seq ON durable_event FIELDS stream_id, stream_seq UNIQUE;",
            // E02-T2 foundation schema (additive).
            "DEFINE TABLE schema_version SCHEMAFULL;",
            "DEFINE FIELD version ON schema_version TYPE int;",
            "DEFINE FIELD applied_ms ON schema_version TYPE int;",
            "DEFINE INDEX schema_version_num ON schema_version FIELDS version UNIQUE;",
            "DEFINE TABLE user_account SCHEMAFULL;",
            "DEFINE FIELD principal ON user_account TYPE string ASSERT $value != '';",
            "DEFINE FIELD password_hash ON user_account TYPE string ASSERT $value != '';",
            "DEFINE FIELD created_ms ON user_account TYPE int;",
            "DEFINE INDEX user_account_principal ON user_account FIELDS principal UNIQUE;",
            "DEFINE TABLE auth_session SCHEMAFULL;",
            "DEFINE FIELD token_hash ON auth_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD principal ON auth_session TYPE string ASSERT $value != '';",
            "DEFINE FIELD expires_ms ON auth_session TYPE int;",
            "DEFINE FIELD revoked ON auth_session TYPE bool;",
            "DEFINE FIELD created_ms ON auth_session TYPE int;",
            "DEFINE INDEX auth_session_token_hash ON auth_session FIELDS token_hash UNIQUE;",
            "DEFINE TABLE workspace SCHEMAFULL;",
            "DEFINE FIELD owner_principal ON workspace TYPE string ASSERT $value != '';",
            "DEFINE FIELD name ON workspace TYPE string ASSERT $value != '';",
            "DEFINE FIELD canonical_path ON workspace TYPE string ASSERT $value != '';",
            "DEFINE FIELD created_ms ON workspace TYPE int;",
            "DEFINE INDEX workspace_owner_path ON workspace FIELDS owner_principal, canonical_path UNIQUE;",
            "DEFINE TABLE user_workspace_selection SCHEMAFULL;",
            "DEFINE FIELD principal ON user_workspace_selection TYPE string ASSERT $value != '';",
            "DEFINE FIELD workspace_id ON user_workspace_selection TYPE string;",
            "DEFINE FIELD updated_ms ON user_workspace_selection TYPE int;",
            "DEFINE INDEX user_ws_selection_principal ON user_workspace_selection FIELDS principal UNIQUE;",
            "DEFINE TABLE agent_profile SCHEMAFULL;",
            "DEFINE FIELD principal ON agent_profile TYPE string ASSERT $value != '';",
            "DEFINE FIELD display_name ON agent_profile TYPE string;",
            "DEFINE FIELD routing_json ON agent_profile TYPE string;",
            "DEFINE FIELD revision ON agent_profile TYPE int;",
            "DEFINE FIELD provenance ON agent_profile TYPE string;",
            "DEFINE INDEX agent_profile_principal ON agent_profile FIELDS principal UNIQUE;",
        ];
        for sql in statements {
            match self.exec(sql).await {
                Ok(()) => {}
                Err(err) if err.contains("already exists") || err.contains("already contains") => {}
                Err(err) => return Err(format!("schema statement failed ({sql}): {err}")),
            }
        }
        Ok(())
    }

    pub async fn get_intent(&self, command_id: &str) -> Result<Option<IntentOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT command_id, principal, session_id, payload_hash, state, \
                 permission_revision, revoked FROM command_intent \
                 WHERE command_id=$cid;",
            )
            .bind(("cid", command_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<IntentOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn get_intent_by_session(
        &self,
        session_id: &str,
    ) -> Result<Option<IntentOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT command_id, principal, session_id, payload_hash, state, \
                 permission_revision, revoked FROM command_intent \
                 WHERE session_id=$sid AND session_id != '';",
            )
            .bind(("sid", session_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<IntentOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn put_intent(
        &self,
        command_id: &str,
        principal: &str,
        session_id: &str,
        payload_hash: &str,
        state: &str,
        permission_revision: i64,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "CREATE command_intent SET command_id=$cid, principal=$principal, \
                 session_id=$sid, payload_hash=$hash, state=$state, \
                 permission_revision=$rev, revoked=false RETURN AFTER;",
            )
            .bind(("cid", command_id.to_string()))
            .bind(("principal", principal.to_string()))
            .bind(("sid", session_id.to_string()))
            .bind(("hash", payload_hash.to_string()))
            .bind(("state", state.to_string()))
            .bind(("rev", permission_revision))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn update_intent(
        &self,
        command_id: &str,
        state: &str,
        session_id: &str,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE command_intent SET state=$state, session_id=$sid \
                 WHERE command_id=$cid RETURN AFTER;",
            )
            .bind(("state", state.to_string()))
            .bind(("sid", session_id.to_string()))
            .bind(("cid", command_id.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn revoke_principal(&self, principal: &str, new_revision: i64) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE command_intent SET revoked=true, permission_revision=$rev \
                 WHERE principal=$principal RETURN AFTER;",
            )
            .bind(("rev", new_revision))
            .bind(("principal", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Insert a durable event mirrored from the Executor spool.
    /// Duplicate event_id (unique index) is reported by the caller via
    /// the returned Err containing the index message; CP treats that
    /// as already-mirrored and continues.
    pub async fn put_durable_event(&self, event: &EventEnvelope) -> Result<(), String> {
        let payload_json = serde_json::to_string(&event.payload).unwrap_or_default();
        let resp = self
            .client
            .query(
                "CREATE durable_event SET event_id=$eid, stream_id=$stream, \
                 stream_seq=$seq, generation=$gen, event_type=$etype, \
                 durability=$dur, payload_json=$payload, received_at_ms=$rms RETURN AFTER;",
            )
            .bind(("eid", event.event_id.clone()))
            .bind(("stream", event.stream_id.clone()))
            .bind(("seq", event.stream_seq as i64))
            .bind(("gen", event.generation as i64))
            .bind(("etype", event.event_type.clone()))
            .bind(("dur", event.durability.clone()))
            .bind(("payload", payload_json))
            .bind(("rms", event.received_at_ms as i64))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(dead_code)]
    pub async fn list_durable_events(
        &self,
        stream_id: &str,
        after_seq: i64,
    ) -> Result<Vec<DurableEventOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT event_id, stream_id, stream_seq, generation, event_type, \
                 durability, payload_json, received_at_ms FROM durable_event \
                 WHERE stream_id=$stream AND stream_seq > $after \
                 ORDER BY stream_seq ASC;",
            )
            .bind(("stream", stream_id.to_string()))
            .bind(("after", after_seq))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<DurableEventOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows)
    }
}

// ---------------------------------------------------------------------------
// E02-T2/T3/T4/T5 foundation repositories (additive over the POC07 journal).
// ---------------------------------------------------------------------------

#[derive(Debug, SurrealValue)]
pub struct UserOut {
    pub principal: String,
    pub password_hash: String,
}

#[derive(Debug, SurrealValue)]
pub struct SessionOut {
    pub token_hash: String,
    pub principal: String,
    pub expires_ms: i64,
    pub revoked: bool,
}

#[derive(Debug, SurrealValue)]
pub struct WorkspaceOut {
    pub rid: String,
    pub owner_principal: String,
    pub name: String,
    pub canonical_path: String,
}

#[derive(Debug, SurrealValue)]
pub struct SelectionOut {
    pub workspace_id: String,
}

#[derive(Debug, SurrealValue)]
pub struct ProfileOut {
    pub principal: String,
    pub display_name: String,
    pub routing_json: String,
    pub revision: i64,
    pub provenance: String,
}

impl Journal {
    /// Versioned migration entry point: ensure current schema, then
    /// record schema_version=1 once (additive, idempotent).
    pub async fn migrate(&self) -> Result<(), String> {
        self.ensure_schema().await?;
        let resp = self
            .client
            .query("SELECT version FROM schema_version WHERE version = 1;")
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
                "CREATE schema_version SET version=1, applied_ms={};",
                crate::events::now_ms()
            ))
            .await?;
        }
        // E03: additive session/attempt schema (version 2).
        self.migrate_v2().await?;
        self.migrate_v3().await?;
        Ok(())
    }

    pub async fn count_users(&self) -> Result<usize, String> {
        let resp = self
            .client
            .query("SELECT principal, password_hash FROM user_account;")
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<UserOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.len())
    }

    pub async fn create_user(&self, principal: &str, password_hash: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "CREATE user_account SET principal=$p, password_hash=$h, created_ms=$now RETURN AFTER;",
            )
            .bind(("p", principal.to_string()))
            .bind(("h", password_hash.to_string()))
            .bind(("now", crate::events::now_ms() as i64))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_user(&self, principal: &str) -> Result<Option<UserOut>, String> {
        let resp = self
            .client
            .query("SELECT principal, password_hash FROM user_account WHERE principal=$p;")
            .bind(("p", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<UserOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn create_session(
        &self,
        token_hash: &str,
        principal: &str,
        expires_ms: i64,
    ) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "CREATE auth_session SET token_hash=$th, principal=$p, expires_ms=$exp, \
                 revoked=false, created_ms=$now RETURN AFTER;",
            )
            .bind(("th", token_hash.to_string()))
            .bind(("p", principal.to_string()))
            .bind(("exp", expires_ms))
            .bind(("now", crate::events::now_ms() as i64))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_session(&self, token_hash: &str) -> Result<Option<SessionOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT token_hash, principal, expires_ms, revoked FROM auth_session \
                 WHERE token_hash=$th;",
            )
            .bind(("th", token_hash.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<SessionOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn revoke_session_by_hash(&self, token_hash: &str) -> Result<(), String> {
        let resp = self
            .client
            .query("UPDATE auth_session SET revoked=true WHERE token_hash=$th RETURN AFTER;")
            .bind(("th", token_hash.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn revoke_user_sessions(&self, principal: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE auth_session SET revoked=true WHERE principal=$p AND revoked=false RETURN AFTER;",
            )
            .bind(("p", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn list_workspaces(&self, owner: &str) -> Result<Vec<WorkspaceOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT meta::id(id) AS rid, owner_principal, name, canonical_path \
                 FROM workspace WHERE owner_principal=$owner ORDER BY canonical_path ASC;",
            )
            .bind(("owner", owner.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<WorkspaceOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub async fn get_workspace(&self, rid: &str) -> Result<Option<WorkspaceOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT meta::id(id) AS rid, owner_principal, name, canonical_path \
                 FROM workspace WHERE meta::id(id) = $rid;",
            )
            .bind(("rid", rid.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<WorkspaceOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }

    pub async fn create_workspace(
        &self,
        rid_hex: &str,
        owner: &str,
        name: &str,
        canonical_path: &str,
    ) -> Result<(), String> {
        let sql = format!(
            "CREATE workspace:{rid_hex} SET owner_principal=$owner, name=$name, \
             canonical_path=$path, created_ms={} RETURN AFTER;",
            crate::events::now_ms()
        );
        let resp = self
            .client
            .query(sql)
            .bind(("owner", owner.to_string()))
            .bind(("name", name.to_string()))
            .bind(("path", canonical_path.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_selection(&self, principal: &str) -> Result<Option<String>, String> {
        let resp = self
            .client
            .query("SELECT workspace_id FROM user_workspace_selection WHERE principal=$p;")
            .bind(("p", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<SelectionOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next().map(|r| r.workspace_id))
    }

    pub async fn set_selection(&self, principal: &str, workspace_id: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(
                "UPDATE user_workspace_selection SET workspace_id=$wid, updated_ms=$now \
                 WHERE principal=$p RETURN AFTER;",
            )
            .bind(("wid", workspace_id.to_string()))
            .bind(("now", crate::events::now_ms() as i64))
            .bind(("p", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let updated: Vec<SelectionOut> = resp.take(0).map_err(|e| e.to_string())?;
        if updated.is_empty() {
            let resp = self
                .client
                .query(
                    "CREATE user_workspace_selection SET principal=$p, workspace_id=$wid, \
                     updated_ms=$now RETURN AFTER;",
                )
                .bind(("p", principal.to_string()))
                .bind(("wid", workspace_id.to_string()))
                .bind(("now", crate::events::now_ms() as i64))
                .await
                .map_err(|e| e.to_string())?;
            let _checked = resp.check().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub async fn create_profile_if_absent(
        &self,
        principal: &str,
        display_name: &str,
        routing_json: &str,
        provenance: &str,
    ) -> Result<(), String> {
        if self.get_profile(principal).await?.is_some() {
            return Ok(());
        }
        let resp = self
            .client
            .query(
                "CREATE agent_profile SET principal=$p, display_name=$dn, \
                 routing_json=$rj, revision=1, provenance=$prov RETURN AFTER;",
            )
            .bind(("p", principal.to_string()))
            .bind(("dn", display_name.to_string()))
            .bind(("rj", routing_json.to_string()))
            .bind(("prov", provenance.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let _checked = resp.check().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_profile(&self, principal: &str) -> Result<Option<ProfileOut>, String> {
        let resp = self
            .client
            .query(
                "SELECT principal, display_name, routing_json, revision, provenance \
                 FROM agent_profile WHERE principal=$p;",
            )
            .bind(("p", principal.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        let rows: Vec<ProfileOut> = resp.take(0).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().next())
    }
}
