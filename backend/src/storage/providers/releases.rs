use std::collections::BTreeSet;

use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    ProviderStore, internal_error,
    sources::{provider_source_restore_required, provider_source_revoked},
    support::{provider_not_found, provider_source_not_found},
};
use crate::{
    adapters::provider_oci::PulledProviderArtifact,
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{ChangeProviderRelease, ProviderIdentity, ProviderInstallation},
};

#[derive(FromRow)]
struct CandidateAdmission {
    restore_quarantined: bool,
    revoked_at: Option<OffsetDateTime>,
    artifact_id: Option<Uuid>,
}

impl ProviderStore {
    pub(crate) async fn history(
        &self,
        provider_id: &str,
    ) -> Result<Vec<ProviderInstallation>, ApplicationError> {
        let installations = sqlx::query_as(
            r#"
SELECT version, index_digest, publisher, automatic, installed_at
FROM provider_installations
WHERE provider_id = $1
ORDER BY installed_at DESC, artifact_id
LIMIT 100
"#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;
        if installations.is_empty() {
            return Err(provider_not_found());
        }
        Ok(installations)
    }

    pub(crate) async fn provider_ids(
        &self,
        source_id: Uuid,
    ) -> Result<Vec<String>, ApplicationError> {
        Ok(sqlx::query_scalar(
            "SELECT provider_id FROM providers WHERE source_id = $1 ORDER BY provider_id",
        )
        .bind(source_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn record_repair(
        &self,
        artifact_id: Uuid,
        artifact: &PulledProviderArtifact,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
WITH repaired AS (
    UPDATE provider_installations
    SET platform = $2, binary_digest = $3, metadata = $4
    WHERE artifact_id = $1
    RETURNING provider_id
)

UPDATE providers SET last_update_error = NULL
WHERE provider_id IN (SELECT provider_id FROM repaired)
"#,
        )
        .bind(artifact_id)
        .bind(&self.platform)
        .bind(&artifact.binary_digest)
        .bind(&artifact.metadata_value)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub(crate) async fn record_automatic_update_error(
        &self,
        command: &ChangeProviderRelease,
        message: &str,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE providers SET last_update_error = $3
WHERE
    provider_id = $1 AND available_index_digest = $2
    AND update_policy = 'automatic'
"#,
        )
        .bind(&command.provider_id)
        .bind(&command.index_digest)
        .bind(message)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub(crate) async fn authorize_candidate(
        &self,
        provider_id: &str,
        expected: Option<Uuid>,
    ) -> Result<(), ApplicationError> {
        let identity = ProviderIdentity::parse(provider_id).map_err(internal_error)?;
        let row: Option<CandidateAdmission> = sqlx::query_as(
            r#"
SELECT s.restore_quarantined, s.revoked_at, p.artifact_id
FROM provider_sources s
LEFT JOIN providers p ON p.provider_id = $2 AND p.source_id = s.id
WHERE s.id = $1
"#,
        )
        .bind(identity.source_id)
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await?;
        let admission = row.ok_or_else(provider_source_not_found)?;
        if admission.revoked_at.is_some() {
            return Err(provider_source_revoked());
        }
        if admission.restore_quarantined {
            return Err(provider_source_restore_required());
        }
        if admission.artifact_id != expected {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "The provider changed while its release was being prepared.",
            ));
        }
        Ok(())
    }

    pub(crate) async fn ready_connections(
        &self,
        provider_id: &str,
    ) -> Result<Vec<(Uuid, i64)>, ApplicationError> {
        Ok(sqlx::query_as(
            r#"
SELECT id, execution_revision
FROM connections
WHERE provider_id = $1 AND status = 'ready'
ORDER BY id
"#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn accounts(
        &self,
        connection_id: Uuid,
    ) -> Result<BTreeSet<(String, String)>, ApplicationError> {
        Ok(sqlx::query_as(
            r#"
SELECT provider_key_namespace, provider_key_value
FROM accounts
WHERE connection_id = $1
"#,
        )
        .bind(connection_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect())
    }

    pub(crate) async fn connection_is_current(
        &self,
        connection_id: Uuid,
        provider_id: &str,
        revision: i64,
    ) -> Result<bool, ApplicationError> {
        Ok(sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE
        id = $1 AND provider_id = $2 AND execution_revision = $3
        AND status = 'ready'
)
"#,
        )
        .bind(connection_id)
        .bind(provider_id)
        .bind(revision)
        .fetch_one(&self.pool)
        .await?)
    }
}
