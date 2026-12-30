//! Revoked accounts, schema v15 (E0406-R2). A revocation is permanent: there is no operation that
//! takes it back. The row says who decided it and when.

use crate::db::{retrying, DbError, Run};
use crate::journal::Journal;
use crate::session_state::RegistryError;
use surrealdb::types::SurrealValue;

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

    /// Store the decision and end every login of that account, in one transaction. The first
    /// decision about an account stays as it was.
    pub async fn store_revocation(
        &self,
        principal: &str,
        by: &str,
        now_ms: i64,
    ) -> Result<(), RegistryError> {
        retrying(|| async {
            self.client
                .query(
                    "BEGIN; \
                     IF array::len((SELECT VALUE principal FROM revocation \
                     WHERE principal=$p)) = 0 { \
                     CREATE revocation SET principal=$p, revoked_by=$by, revoked_ms=$now \
                     RETURN NONE; }; \
                     UPDATE auth_session SET revoked=true WHERE principal=$p RETURN NONE; \
                     COMMIT;",
                )
                .bind(("p", principal.to_string()))
                .bind(("by", by.to_string()))
                .bind(("now", now_ms))
                .run()
                .await?;
            Ok(())
        })
        .await
    }
}
