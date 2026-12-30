//! Context checkpoints (E04.08) and the audit of recovery actions (E04.09), schema v13.
//!
//! A checkpoint is what the registry knew about one session at one moment, with the reason it was
//! written. It holds no transcript and nothing anybody guessed. A row is written once, in one
//! statement, and never changed; `digest` covers its content, so a row that was damaged or edited
//! is recognised and not used. What the workspace looked like is kept apart, once per distinct state.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::session_state::RegistryError;
use sha2::{Digest, Sha256};
use surrealdb::types::SurrealValue;

#[derive(Debug, Clone, Default, SurrealValue)]
pub struct Checkpoint {
    pub checkpoint_id: String,
    pub hq_session_id: String,
    /// 1, 2, 3 … per session.
    pub revision: i64,
    pub attempt_id: String,
    pub attempt_no: i64,
    pub native_session_id: String,
    pub profile_principal: String,
    pub profile_revision: i64,
    pub executor_instance_id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub reason: String,
    pub phase: String,
    /// Goal, scope, acceptance, last instruction, what was done, what waits (JSON).
    pub body_json: String,
    /// The `workspace_snapshot` taken with it; empty = the workspace could not be read.
    pub snapshot_digest: String,
    pub event_seq: i64,
    /// What must differ for another checkpoint to be worth writing.
    pub material_digest: String,
    pub digest: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, Default, SurrealValue)]
pub struct Snapshot {
    pub digest: String,
    /// `{path: [size, sha256]}`.
    pub files_json: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, SurrealValue)]
pub struct Audit {
    pub audit_id: String,
    pub hq_session_id: String,
    pub attempt_id: String,
    pub action: String,
    pub principal: String,
    pub at_ms: i64,
    pub outcome_json: String,
}

impl Snapshot {
    /// The digest these files should have.
    pub fn content_digest(files_json: &str, truncated: bool) -> String {
        sha(&[files_json, if truncated { "cut" } else { "all" }])
    }

    pub fn is_intact(&self) -> bool {
        self.digest == Self::content_digest(&self.files_json, self.truncated)
    }
}

const COLS: &str = "checkpoint_id, hq_session_id, revision, attempt_id, attempt_no, \
    native_session_id, profile_principal, profile_revision, executor_instance_id, workspace_id, \
    workspace_name, reason, phase, body_json, snapshot_digest, event_seq, material_digest, digest, \
    created_ms";
const SNAPSHOT_COLS: &str = "digest, files_json, truncated";
const AUDIT_COLS: &str =
    "audit_id, hq_session_id, attempt_id, action, principal, at_ms, outcome_json";

pub fn sha(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Checkpoint {
    /// The digest its content should have.
    pub fn content_digest(&self) -> String {
        let numbers = format!(
            "{} {} {} {} {}",
            self.revision, self.attempt_no, self.profile_revision, self.event_seq, self.created_ms
        );
        sha(&[
            &self.checkpoint_id,
            &self.hq_session_id,
            &self.attempt_id,
            &self.native_session_id,
            &self.profile_principal,
            &self.executor_instance_id,
            &self.workspace_id,
            &self.workspace_name,
            &self.reason,
            &self.phase,
            &self.body_json,
            &self.snapshot_digest,
            &self.material_digest,
            &numbers,
        ])
    }

    pub fn is_intact(&self) -> bool {
        self.digest == self.content_digest()
    }
}

fn now() -> i64 {
    crate::events::now_ms() as i64
}

impl Journal {
    /// Schema v13 (E04.08, E04.09).
    pub(crate) async fn migrate_v13(&self) -> Result<(), String> {
        let mut sql =
            vec!["DEFINE FIELD host_boot_id ON execution_attempt TYPE option<string>;".to_string()];
        let ints = [
            "revision",
            "attempt_no",
            "profile_revision",
            "event_seq",
            "created_ms",
            "at_ms",
        ];
        for (table, cols) in [
            ("context_checkpoint", COLS),
            ("workspace_snapshot", SNAPSHOT_COLS),
            ("recovery_audit", AUDIT_COLS),
        ] {
            sql.push(format!("DEFINE TABLE {table} SCHEMAFULL;"));
            for field in cols.split(',').map(str::trim) {
                let ty = match field {
                    "truncated" => "bool",
                    f if ints.contains(&f) => "int",
                    _ => "string",
                };
                sql.push(format!("DEFINE FIELD {field} ON {table} TYPE {ty};"));
            }
        }
        for (table, name, fields) in [
            ("context_checkpoint", "id", "checkpoint_id"),
            ("context_checkpoint", "revision", "hq_session_id, revision"),
            ("workspace_snapshot", "digest", "digest"),
            ("recovery_audit", "id", "audit_id"),
        ] {
            sql.push(format!(
                "DEFINE INDEX {table}_{name} ON {table} FIELDS {fields} UNIQUE;"
            ));
        }
        self.define(13, &sql).await
    }

    /// Where the process of this attempt was started. Set once.
    pub async fn set_attempt_boot(&self, attempt_id: &str, boot: &str) -> Result<(), DbError> {
        self.client
            .query(
                "UPDATE execution_attempt SET host_boot_id=$boot \
                 WHERE attempt_id=$aid AND (host_boot_id ?? '') = '';",
            )
            .bind(("aid", attempt_id.to_string()))
            .bind(("boot", boot.to_string()))
            .run()
            .await?;
        Ok(())
    }

    /// Add `item` as the next revision of its session, unless the latest intact one says the same
    /// (`material_digest`). Returns the revision that now holds this state.
    pub async fn add_checkpoint(
        &self,
        item: &Checkpoint,
        snapshot: Option<&Snapshot>,
    ) -> Result<i64, RegistryError> {
        if let Some(s) = snapshot {
            self.keep_snapshot(s).await?;
        }
        retrying(|| async {
            let all = self.checkpoints(&item.hq_session_id).await?;
            let latest = all.iter().find(|c| c.is_intact());
            if let Some(same) = latest.filter(|c| c.material_digest == item.material_digest) {
                return Ok(same.revision);
            }
            let mut new = item.clone();
            new.revision = all.first().map_or(0, |c| c.revision) + 1;
            new.checkpoint_id = format!("ckpt-{}-{}", new.hq_session_id, new.revision);
            new.created_ms = now();
            new.digest = new.content_digest();
            let revision = new.revision;
            self.client
                .query("CREATE context_checkpoint CONTENT $item RETURN NONE;")
                .bind(("item", new))
                .run()
                .await?;
            Ok(revision)
        })
        .await
    }

    async fn keep_snapshot(&self, s: &Snapshot) -> Result<(), DbError> {
        if self.snapshot(&s.digest).await?.is_some() {
            return Ok(());
        }
        // A damaged one of the same name makes way.
        self.client
            .query("DELETE workspace_snapshot WHERE digest=$d;")
            .bind(("d", s.digest.clone()))
            .run()
            .await?;
        let made = self
            .client
            .query("CREATE workspace_snapshot CONTENT $item RETURN NONE;")
            .bind(("item", s.clone()))
            .run()
            .await;
        match made {
            // Somebody else kept the same state meanwhile.
            Err(e) if self.snapshot(&s.digest).await?.is_none() => Err(e),
            _ => Ok(()),
        }
    }

    pub async fn snapshot(&self, digest: &str) -> Result<Option<Snapshot>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {SNAPSHOT_COLS} FROM workspace_snapshot WHERE digest=$d;"
            ))
            .bind(("d", digest.to_string()))
            .run()
            .await?;
        let rows: Vec<Snapshot> = resp.take(0)?;
        Ok(rows.into_iter().find(Snapshot::is_intact))
    }

    /// Newest first.
    pub async fn checkpoints(&self, sid: &str) -> Result<Vec<Checkpoint>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {COLS} FROM context_checkpoint WHERE hq_session_id=$sid \
                 ORDER BY revision DESC LIMIT 50;"
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn add_audit(&self, item: &Audit) -> Result<(), DbError> {
        self.client
            .query("CREATE recovery_audit CONTENT $item RETURN NONE;")
            .bind(("item", item.clone()))
            .run()
            .await?;
        Ok(())
    }

    /// Newest first.
    pub async fn audits(&self, sid: &str) -> Result<Vec<Audit>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {AUDIT_COLS} FROM recovery_audit WHERE hq_session_id=$sid \
                 ORDER BY at_ms DESC LIMIT 20;"
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_checkpoint_is_not_intact() {
        let mut c = Checkpoint {
            hq_session_id: "ses-1".into(),
            revision: 1,
            body_json: "{}".into(),
            ..Default::default()
        };
        c.digest = c.content_digest();
        assert!(c.is_intact());
        for change in [
            |c: &mut Checkpoint| c.body_json.push('x'),
            |c: &mut Checkpoint| c.hq_session_id = "ses-2".into(),
            |c: &mut Checkpoint| c.revision = 2,
            |c: &mut Checkpoint| c.snapshot_digest = "other".into(),
        ] {
            let mut other = c.clone();
            change(&mut other);
            assert!(!other.is_intact());
        }
    }
}
