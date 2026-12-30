//! Revoked accounts, schema v15 (E0406-R2). A revocation is permanent: there is no operation that
//! takes it back. The row says who decided it and when.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::session_state::RegistryError;
use surrealdb::types::SurrealValue;

/// What became of a decision to revoke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Stored,
    /// Nobody would be left who can administer: nothing was changed.
    LastOwner,
    CallerRevoked,
}

#[derive(Debug, Clone, serde::Serialize, SurrealValue)]
pub struct Revocation {
    pub principal: String,
    pub revoked_by: String,
    pub revoked_ms: i64,
}

impl Journal {
    pub(crate) async fn migrate_v15(&self) -> Result<(), String> {
        let sql = [
            "DEFINE TABLE revocation SCHEMAFULL;",
            "DEFINE FIELD principal ON revocation TYPE string ASSERT $value != '';",
            "DEFINE FIELD revoked_by ON revocation TYPE string;",
            "DEFINE FIELD revoked_ms ON revocation TYPE int;",
            "DEFINE INDEX revocation_principal ON revocation FIELDS principal UNIQUE;",
        ]
        .map(String::from);
        self.define(15, &sql).await?;
        Ok(())
    }

    pub async fn revocations(&self) -> Result<Vec<Revocation>, DbError> {
        let mut resp = self
            .client
            .query(
                "SELECT principal, revoked_by, revoked_ms FROM revocation ORDER BY revoked_ms ASC;",
            )
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// The guard every decision about an owner writes, so that two made at the same moment
    /// collide and one of them has to look again (schema v16).
    pub(crate) async fn migrate_v16(&self) -> Result<(), String> {
        let sql = [
            "DEFINE TABLE owner_guard SCHEMAFULL;",
            "DEFINE FIELD rev ON owner_guard TYPE int;",
        ]
        .map(String::from);
        self.define(16, &sql).await
    }

    /// Store the decision and end every login of that account, in one transaction. The first
    /// decision about an account stays as it was.
    ///
    /// `owners`: the accounts that can log in and administer. The decision is not taken if it
    /// would leave none of them, nor if whoever makes it has been revoked meanwhile.
    pub async fn store_revocation(
        &self,
        principal: &str,
        by: &str,
        now_ms: i64,
        owners: &[String],
    ) -> Result<Decision, RegistryError> {
        retrying(|| async {
            let done = self
                .client
                .query(
                    "BEGIN; \
                     UPSERT owner_guard:one SET rev = (rev ?? 0) + 1 RETURN NONE; \
                     LET $gone = (SELECT VALUE principal FROM revocation); \
                     IF $by != $p AND $by IN $gone { THROW 'AHQ_CALLER_REVOKED'; }; \
                     IF $p IN $owners AND $p NOT IN $gone \
                     AND array::len(array::complement($owners, array::add($gone, $p))) = 0 \
                     { THROW 'AHQ_LAST_OWNER'; }; \
                     IF $p NOT IN $gone { \
                     CREATE revocation SET principal=$p, revoked_by=$by, revoked_ms=$now \
                     RETURN NONE; }; \
                     UPDATE auth_session SET revoked=true WHERE principal=$p RETURN NONE; \
                     COMMIT;",
                )
                .bind(("p", principal.to_string()))
                .bind(("by", by.to_string()))
                .bind(("now", now_ms))
                .bind(("owners", owners.to_vec()))
                .run()
                .await;
            match done {
                Ok(_) => Ok(Decision::Stored),
                Err(e) if e.message.contains("AHQ_LAST_OWNER") => Ok(Decision::LastOwner),
                Err(e) if e.message.contains("AHQ_CALLER_REVOKED") => Ok(Decision::CallerRevoked),
                Err(e) => Err(e.into()),
            }
        })
        .await
    }
}
