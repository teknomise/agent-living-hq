//! POC07.1 SurrealDB journal (CP side).
//!
//! Stores command intents (durable before dispatch) and a mirror of
//! durable-class events. The Executor ledger remains the dispatch
//! authority; this journal is the CP-side durable record used for
//! uncertain-command reconciliation and post-restart ownership /
//! revocation lookups. SurrealDB server 4.0.2 + Rust SDK 4.1.0
//! (the POC02.2-proven pairing). No Live Queries are used.

use crate::events::EventEnvelope;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;
use std::time::Duration;

pub type JournalClient = Surreal<Any>;

#[derive(Debug)]
pub struct Journal {
    client: JournalClient,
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

    async fn exec(&self, sql: &str) -> Result<(), String> {
        let resp = self
            .client
            .query(sql)
            .await
            .map_err(|e| e.to_string())?;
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
        ];
        for sql in statements {
            match self.exec(sql).await {
                Ok(()) => {}
                Err(err) if err.contains("already exists") => {}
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

    pub async fn revoke_principal(
        &self,
        principal: &str,
        new_revision: i64,
    ) -> Result<(), String> {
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
