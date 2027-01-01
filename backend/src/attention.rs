//! What needs a human (E04.07): the persistent registry of attention items.
//!
//! An item stands for one thing somebody has to decide or look at. Its `dedupe_key` names that thing,
//! so the same event seen again, after a reconnect or a restart, finds the item and adds nothing.
//! Items are only closed here by a caller that has proof; reading or acknowledging one closes nothing.
//!
//! `OPEN` and `ACKNOWLEDGED` can be answered. `UNVERIFIED` is still open, but its source could not be
//! asked, so no answer is offered. Everything else is closed.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::session_state::RegistryError;
use surrealdb::types::SurrealValue;

pub const OPEN: &str = "OPEN";
pub const ACKNOWLEDGED: &str = "ACKNOWLEDGED";
pub const UNVERIFIED: &str = "UNVERIFIED";
pub const RESOLVED: &str = "RESOLVED";
pub const REJECTED: &str = "REJECTED";
pub const EXPIRED: &str = "EXPIRED";
pub const CANCELLED: &str = "CANCELLED";
pub const SUPERSEDED: &str = "SUPERSEDED";

/// The states in which an item still needs somebody.
const ACTIVE: &str = "'OPEN','ACKNOWLEDGED','UNVERIFIED'";

pub fn is_active(state: &str) -> bool {
    [OPEN, ACKNOWLEDGED, UNVERIFIED].contains(&state)
}

/// Kinds of item.
pub mod kind {
    /// The runtime asks before it does something.
    pub const PERMISSION: &str = "permission";
    /// An execution whose end or outcome cannot be proven.
    pub const RECOVERY: &str = "recovery";
    /// A queued instruction that cannot run until somebody does something.
    pub const BLOCKED: &str = "blocked";
    /// The host cannot run anything until somebody does something.
    pub const RESOURCE: &str = "resource";
    /// An execution failed without anybody asking for that.
    pub const FAILURE: &str = "failure";
    /// Work is held back by a provider until somebody does something (E04.10).
    pub const QUOTA: &str = "quota";
}

#[derive(Debug, Clone, Default, SurrealValue)]
pub struct Attention {
    pub attention_id: String,
    pub dedupe_key: String,
    pub kind: String,
    /// Where it was seen: `runtime`, `registry` or `scheduler`.
    pub source: String,
    /// Who may answer it.
    pub principal: String,
    pub profile_principal: String,
    pub profile_revision: i64,
    pub hq_session_id: String,
    pub native_session_id: String,
    pub attempt_id: String,
    pub executor_instance_id: String,
    pub native_request_id: String,
    pub reason: String,
    /// What is asked about, as the source told it (JSON).
    pub detail_json: String,
    /// The actions this kind allows. What is offered now also depends on `state`.
    pub actions_json: String,
    pub state: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub acknowledged_ms: i64,
    pub acknowledged_by: String,
    pub resolved_ms: i64,
    pub resolved_by: String,
    pub decision: String,
    pub evidence_json: String,
}

pub(crate) const COLS: &str =
    "attention_id, dedupe_key, kind, source, principal, profile_principal, \
    profile_revision, hq_session_id, native_session_id, attempt_id, executor_instance_id, \
    native_request_id, reason, detail_json, actions_json, state, created_ms, updated_ms, \
    acknowledged_ms, acknowledged_by, resolved_ms, resolved_by, decision, evidence_json";

fn now() -> i64 {
    crate::events::now_ms() as i64
}

impl Journal {
    /// E04.07, part of schema v12.
    pub(crate) async fn migrate_attention(&self) -> Result<(), String> {
        let mut sql = vec!["DEFINE TABLE attention_item SCHEMAFULL;".to_string()];
        let ints = [
            "profile_revision",
            "created_ms",
            "updated_ms",
            "acknowledged_ms",
            "resolved_ms",
        ];
        for field in COLS.split(',').map(str::trim) {
            let ty = if ints.contains(&field) {
                "int"
            } else {
                "string"
            };
            sql.push(format!("DEFINE FIELD {field} ON attention_item TYPE {ty};"));
        }
        for field in ["attention_id", "dedupe_key"] {
            sql.push(format!(
                "DEFINE INDEX attention_item_{field} ON attention_item FIELDS {field} UNIQUE;"
            ));
        }
        self.define(12, &sql).await
    }

    /// When attention started to be recorded here: what failed before that asks for nobody.
    pub async fn attention_since_ms(&self) -> Result<i64, DbError> {
        let mut resp = self
            .client
            .query("SELECT VALUE applied_ms FROM schema_version WHERE version = 12;")
            .run()
            .await?;
        let at: Vec<i64> = resp.take(0)?;
        Ok(at.first().copied().unwrap_or(i64::MAX))
    }

    async fn attention_where(&self, cond: &str, v: &str) -> Result<Vec<Attention>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {COLS} FROM attention_item WHERE {cond} ORDER BY created_ms ASC;"
            ))
            .bind(("v", v.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn attention(&self, id: &str) -> Result<Option<Attention>, DbError> {
        Ok(self.attention_where("attention_id=$v", id).await?.pop())
    }

    pub async fn attention_by_key(&self, key: &str) -> Result<Option<Attention>, DbError> {
        Ok(self.attention_where("dedupe_key=$v", key).await?.pop())
    }

    /// Everything one owner was ever asked, oldest first.
    pub async fn attention_of(&self, principal: &str) -> Result<Vec<Attention>, DbError> {
        self.attention_where("principal=$v", principal).await
    }

    /// The same without what belongs to a session in a workspace the owner lost to another
    /// (E05.5.1.1).
    pub async fn attention_held_by(&self, principal: &str) -> Result<Vec<Attention>, DbError> {
        let cond = "principal=$v AND hq_session_id NOT IN \
             (SELECT VALUE sid FROM agent_session WHERE owner_principal=$v AND workspace_id IN \
              (SELECT VALUE meta::id(id) FROM workspace WHERE owner_principal!=$v))";
        self.attention_where(cond, principal).await
    }

    pub async fn session_attention(&self, sid: &str) -> Result<Vec<Attention>, DbError> {
        self.attention_where("hq_session_id=$v", sid).await
    }

    pub async fn active_of_kind(&self, kind: &str) -> Result<Vec<Attention>, DbError> {
        let cond = format!("kind=$v AND state IN [{ACTIVE}]");
        self.attention_where(&cond, kind).await
    }

    /// The sessions that have something open.
    pub async fn sessions_with_attention(&self) -> Result<Vec<String>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT VALUE hq_session_id FROM attention_item WHERE state IN [{ACTIVE}];"
            ))
            .run()
            .await?;
        let mut sids: Vec<String> = resp.take(0)?;
        sids.sort_unstable();
        sids.dedup();
        Ok(sids)
    }

    /// Record that `item` needs somebody. If its key is known, nothing is added; a closed item is
    /// opened again only when its state is one of `reopen`.
    pub async fn open_attention(
        &self,
        item: &Attention,
        reopen: &[&str],
    ) -> Result<(), RegistryError> {
        retrying(|| async {
            if let Some(known) = self.attention_by_key(&item.dedupe_key).await? {
                if reopen.contains(&known.state.as_str()) {
                    self.client
                        .query(
                            "UPDATE attention_item SET state='OPEN', updated_ms=$now, resolved_ms=0, \
                             resolved_by='', decision='', evidence_json='', reason=$why, \
                             acknowledged_ms=0, acknowledged_by='' \
                             WHERE attention_id=$id;",
                        )
                        .bind(("id", known.attention_id))
                        .bind(("why", item.reason.clone()))
                        .bind(("now", now()))
                        .run()
                        .await?;
                }
                return Ok(());
            }
            let mut new = item.clone();
            new.state = OPEN.into();
            new.created_ms = now();
            new.updated_ms = new.created_ms;
            let made = self
                .client
                .query("CREATE attention_item CONTENT $item RETURN NONE;")
                .bind(("item", new))
                .run()
                .await;
            match made {
                // Somebody else saw it at the same moment.
                Err(e) if e.message.contains("already contains") => Ok(()),
                other => Ok(other.map(|_| ())?),
            }
        })
        .await
    }

    /// An item about something that several entries wait for now points at another one of them.
    /// It stays the same item: who saw it has still seen it.
    pub async fn move_attention(&self, id: &str, to: &Attention) -> Result<(), RegistryError> {
        retrying(|| async {
            self.client
                .query(
                    "UPDATE attention_item SET hq_session_id=$sid, attempt_id=$aid, \
                     native_session_id=$native, executor_instance_id=$exe, updated_ms=$now \
                     WHERE attention_id=$id;",
                )
                .bind(("id", id.to_string()))
                .bind(("sid", to.hq_session_id.clone()))
                .bind(("aid", to.attempt_id.clone()))
                .bind(("native", to.native_session_id.clone()))
                .bind(("exe", to.executor_instance_id.clone()))
                .bind(("now", now()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// Close an item that is still active. False = it was closed already; its first end stands.
    pub async fn close_attention(
        &self,
        id: &str,
        state: &str,
        decision: &str,
        by: &str,
        evidence: &str,
    ) -> Result<bool, RegistryError> {
        retrying(|| async {
            let mut resp = self
                .client
                .query(format!(
                    "UPDATE attention_item SET state=$state, decision=$decision, resolved_by=$by, \
                     evidence_json=$ev, resolved_ms=$now, updated_ms=$now \
                     WHERE attention_id=$id AND state IN [{ACTIVE}] RETURN VALUE attention_id;"
                ))
                .bind(("id", id.to_string()))
                .bind(("state", state.to_string()))
                .bind(("decision", decision.to_string()))
                .bind(("by", by.to_string()))
                .bind(("ev", evidence.to_string()))
                .bind(("now", now()))
                .run()
                .await?;
            let done: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!done.is_empty())
        })
        .await
    }

    /// The source of an active item cannot be asked (`false`), or says it still stands (`true`).
    pub async fn verify_attention(&self, id: &str, verified: bool) -> Result<(), RegistryError> {
        retrying(|| async {
            let query = if verified {
                "UPDATE attention_item SET state = IF acknowledged_ms > 0 { 'ACKNOWLEDGED' } \
                 ELSE { 'OPEN' }, updated_ms=$now WHERE attention_id=$id AND state='UNVERIFIED';"
            } else {
                "UPDATE attention_item SET state='UNVERIFIED', updated_ms=$now \
                 WHERE attention_id=$id AND state IN ['OPEN','ACKNOWLEDGED'];"
            };
            self.client
                .query(query)
                .bind(("id", id.to_string()))
                .bind(("now", now()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// At a start of the Control Plane nothing has been confirmed yet.
    pub async fn distrust_all_attention(&self) -> Result<(), RegistryError> {
        retrying(|| async {
            self.client
                .query(
                    "UPDATE attention_item SET state='UNVERIFIED', updated_ms=$now \
                     WHERE kind='permission' AND state IN ['OPEN','ACKNOWLEDGED'];",
                )
                .bind(("now", now()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }

    /// Somebody has seen it. That answers nothing.
    pub async fn acknowledge_attention(&self, id: &str, by: &str) -> Result<(), RegistryError> {
        retrying(|| async {
            self.client
                .query(format!(
                    "UPDATE attention_item SET acknowledged_ms=$now, acknowledged_by=$by, \
                     state = IF state = 'OPEN' {{ 'ACKNOWLEDGED' }} ELSE {{ state }}, updated_ms=$now \
                     WHERE attention_id=$id AND acknowledged_ms = 0 AND state IN [{ACTIVE}];"
                ))
                .bind(("id", id.to_string()))
                .bind(("by", by.to_string()))
                .bind(("now", now()))
                .run()
                .await?;
            Ok(())
        })
        .await
    }
}
