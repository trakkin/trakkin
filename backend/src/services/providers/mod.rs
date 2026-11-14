mod api;
mod artifacts;
mod cache;
mod lifecycle;
mod publisher;
mod sources;
mod support;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::{
    adapters::{
        oci::valid_digest,
        provider::AdapterProcessLauncher,
        provider_oci::{
            InspectedProviderArtifact, MAXIMUM_BINARY_BYTES, ProviderArtifactSource,
            PulledProviderArtifact,
        },
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderSourceChecks, ChangeProviderSourceTrust,
        ChangeProviderUpdatePolicy, InspectProviderRelease, InstallProvider, ProviderApiFuture,
        ProviderDeployment, ProviderDisplay, ProviderFuture, ProviderHistorySnapshot,
        ProviderIdentity, ProviderLaunchError, ProviderLaunchResolver, ProviderLaunchTarget,
        ProviderMaintainerSnapshot, ProviderRegistryApi, ProviderReleaseCompatibility,
        ProviderReleaseInspectionSnapshot, ProviderSnapshot, ProviderSourceSnapshot,
        ProviderUpdatePolicy, ProviderUpdateSnapshot, RefreshProviderSource, RemoveProvider,
        RemoveProviderSource, RetainedProviderInstallationSnapshot, RollbackProvider,
        TrustProviderSource, UpdateProvider,
    },
};
use artifacts::{artifact_matches, remove_path_if_present};
use sources::{SourceRow, provider_source_restore_required, provider_source_revoked};
use support::*;

pub(crate) const RESTORE_REFRESH_REQUIRED: &str =
    "Refresh this provider source after restoring a backup.";
const PROVIDER_EXECUTABLE: &str = "provider";
const DEFAULT_CACHE_MAXIMUM_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const DEFAULT_CACHE_MAXIMUM_ARTIFACTS: u16 = 1024;

#[derive(Clone)]
pub struct PostgresProviderRegistry {
    pool: PgPool,
    persistent_root: PathBuf,
    runtime_root: PathBuf,
    artifact_source: Arc<dyn ProviderArtifactSource>,
    platform: String,
    cache_maximum_bytes: u64,
    cache_maximum_artifacts: u16,
}

#[derive(Clone)]
pub struct ProbedProviderRegistry {
    registry: PostgresProviderRegistry,
    launcher: AdapterProcessLauncher<PostgresProviderRegistry>,
    connections: Option<crate::storage::connections::PostgresConnectionRepository>,
}

struct PreparedArtifact {
    artifact_id: Uuid,
    artifact: PulledProviderArtifact,
}

#[derive(Clone)]
enum ProviderSelection {
    Forward,
    Rollback,
    OperatorRecovery(String),
}

#[derive(FromRow)]
struct RetainedProviderArtifactRow {
    artifact_id: Uuid,
    version: String,
    platform: String,
    index_digest: String,
    manifest_digest: String,
    metadata_digest: String,
    binary_digest: String,
    metadata: Value,
}

#[derive(FromRow)]
struct RetainedProviderHistoryRow {
    artifact_id: Uuid,
    version: String,
    index_digest: String,
    binary_digest: String,
    platform: Option<String>,
    metadata: Option<Value>,
    active: bool,
}

#[derive(FromRow)]
struct ProviderRow {
    publisher: Option<String>,
    provider_id: String,
    source_id: Uuid,
    #[sqlx(json)]
    metadata: ProviderDisplay,
    version: String,
    platform: String,
    index_digest: String,
    binary_digest: String,
    update_policy: ProviderUpdatePolicy,
    available_version: Option<String>,
    available_index_digest: Option<String>,
    available_discovered_at: Option<OffsetDateTime>,
    last_update_error: Option<String>,
    installed_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct UpdateTargetRow {
    update_policy: ProviderUpdatePolicy,
    available_index_digest: Option<String>,
    available_version: Option<String>,
    artifact_id: Uuid,
    generation: i64,
    version: String,
    index_digest: String,
    #[sqlx(flatten)]
    source: SourceRow,
}

#[derive(FromRow)]
struct LockedProviderRow {
    artifact_id: Uuid,
    version: String,
}

impl ProviderSelection {
    fn kind(&self) -> &'static str {
        match self {
            Self::Forward => "activate",
            Self::Rollback => "rollback",
            Self::OperatorRecovery(_) => "operator_recovery",
        }
    }

    fn reason(&self) -> Option<&str> {
        match self {
            Self::OperatorRecovery(reason) => Some(reason),
            _ => None,
        }
    }
}

impl PostgresProviderRegistry {
    pub fn with_trusted_tls_roots(
        mut self,
        certificates: Vec<Vec<u8>>,
    ) -> Result<Self, ApplicationError> {
        let oci = crate::adapters::provider_oci::OciProviderSource::with_root_certificates(
            certificates
                .into_iter()
                .map(|data| oci_client::client::Certificate {
                    encoding: oci_client::client::CertificateEncoding::Der,
                    data,
                })
                .collect(),
        )?;
        self.artifact_source = Arc::new(oci);
        Ok(self)
    }

    pub fn with_cache_limits(
        mut self,
        maximum_bytes: u64,
        maximum_artifacts: u16,
    ) -> Result<Self, ApplicationError> {
        if maximum_bytes == 0 || maximum_artifacts == 0 {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidField,
                "provider cache limits must be positive",
            ));
        }
        self.cache_maximum_bytes = maximum_bytes;
        self.cache_maximum_artifacts = maximum_artifacts;
        Ok(self)
    }

    pub fn new(
        pool: PgPool,
        persistent_root: impl Into<PathBuf>,
        runtime_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            artifact_source: Arc::new(crate::adapters::provider_oci::OciProviderSource::default()),
            pool,
            persistent_root: persistent_root.into(),
            runtime_root: runtime_root.into().join("executables"),
            platform: host_platform(),
            cache_maximum_bytes: DEFAULT_CACHE_MAXIMUM_BYTES,
            cache_maximum_artifacts: DEFAULT_CACHE_MAXIMUM_ARTIFACTS,
        }
    }

    async fn providers(&self) -> Result<Vec<ProviderSnapshot>, ApplicationError> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT
    provider_id, source_id, metadata,
    (
        SELECT publisher FROM provider_release_decisions
        WHERE artifact_id = providers.artifact_id
    ) AS publisher,
    version, platform, index_digest,
    binary_digest,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error, installed_at, updated_at
FROM providers
",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?
        .into_iter()
        .map(ProviderRow::snapshot)
        .collect()
    }

    async fn provider(&self, provider_id: &str) -> Result<ProviderSnapshot, ApplicationError> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT
    provider_id, source_id, metadata,
    (
        SELECT publisher FROM provider_release_decisions
        WHERE artifact_id = providers.artifact_id
    ) AS publisher,
    version, platform, index_digest,
    binary_digest,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error, installed_at, updated_at
FROM providers
WHERE provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_not_found)?
        .snapshot()
    }

    async fn discard_candidate(&self, artifact_id: Uuid) {
        if let Err(error) = remove_path_if_present(&self.artifact_directory(artifact_id)).await {
            tracing::warn!(%artifact_id, kind = ?error.kind(), "unable to remove rejected provider candidate");
        }
    }

    async fn commit_install(
        &self,
        command: InstallProvider,
        prepared: PreparedArtifact,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        if let Err(error) = self
            .authorize_activation(
                &mut transaction,
                command.source_id,
                &command.provider_id,
                &command.version,
                &prepared,
            )
            .await
        {
            self.discard_candidate(prepared.artifact_id).await;
            return Err(error);
        }
        let result = sqlx::query(
            "INSERT INTO providers (
    provider_id, artifact_id, source_id, version, platform, index_digest,
    manifest_digest, metadata_digest, binary_digest, metadata, update_policy,
    installed_at, updated_at
) VALUES (
    $1, $2, $3, $4, $5, $6,
    $7, $8, $9, $10, $11, $12, $12
)
",
        )
        .bind(&command.provider_id)
        .bind(prepared.artifact_id)
        .bind(command.source_id)
        .bind(&command.version)
        .bind(&self.platform)
        .bind(&prepared.artifact.index_digest)
        .bind(&prepared.artifact.manifest_digest)
        .bind(&prepared.artifact.metadata_digest)
        .bind(&prepared.artifact.binary_digest)
        .bind(&prepared.artifact.metadata_value)
        .bind(command.update_policy)
        .bind(command.installed_at)
        .execute(&mut *transaction)
        .await;
        if let Err(error) = result {
            self.discard_candidate(prepared.artifact_id).await;
            return Err(if has_database_code(&error, "23505") {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderAlreadyInstalled,
                    "this provider identity is already installed",
                )
            } else if has_database_code(&error, "23503") {
                provider_source_not_found()
            } else {
                internal_error(error)
            });
        }
        transaction.commit().await.map_err(internal_error)?;
        self.provider(&command.provider_id).await
    }

    async fn update_target(&self, provider_id: &str) -> Result<UpdateTargetRow, ApplicationError> {
        sqlx::query_as::<_, UpdateTargetRow>(
            "SELECT
    provider.artifact_id,
    provider.version,
    provider.update_policy,
    provider.available_index_digest,
    provider.available_version,
    provider.index_digest,
    deployment.generation,
    source.id, source.repository_url,
    source.publisher,
    source.available_providers,
    source.trusted_at,
    source.revoked_at,
    source.restore_quarantined,
    source.automatic_checks,
    source.check_interval_minutes,
    source.last_checked_at,
    source.last_error
FROM providers AS provider
INNER JOIN provider_sources AS source ON source.id = provider.source_id
INNER JOIN
    provider_deployments AS deployment
    ON
        deployment.provider_id = provider.provider_id
        AND deployment.artifact_id = provider.artifact_id
WHERE provider.provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_not_found)
    }

    async fn commit_update(
        &self,
        command: UpdateProvider,
        current: UpdateTargetRow,
        prepared: PreparedArtifact,
        expected_connections: Vec<(Uuid, i64)>,
        selection: ProviderSelection,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        let staged: Result<(), ApplicationError> = async {
            self.authorize_activation(
                &mut transaction,
                current.source.id,
                &command.provider_id,
                &command.version,
                &prepared,
            )
            .await?;
            let locked = sqlx::query_as::<_, LockedProviderRow>(
                "SELECT artifact_id, version
FROM providers
WHERE provider_id = $1
FOR UPDATE
",
            )
            .bind(&command.provider_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(internal_error)?
            .ok_or_else(provider_not_found)?;
            if locked.artifact_id != current.artifact_id || locked.version != current.version {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "provider changed while its update was being prepared",
                ));
            }
            let generation: i64 = sqlx::query_scalar(
                "SELECT generation
FROM provider_deployments
WHERE provider_id = $1 AND artifact_id = $2
FOR UPDATE
",
            )
            .bind(&command.provider_id)
            .bind(current.artifact_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(internal_error)?;
            if generation != current.generation {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "provider generation changed during preflight",
                ));
            }
            let connections: Vec<(Uuid, i64)> = sqlx::query_as(
                "SELECT connection.id, connection.execution_revision
FROM connections connection
WHERE
    connection.provider_id = $1
    AND connection.status = 'ready'
ORDER BY connection.id FOR SHARE OF connection
",
            )
            .bind(&command.provider_id)
            .fetch_all(&mut *transaction)
            .await
            .map_err(internal_error)?;
            if connections != expected_connections {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "connections changed while the provider update was being validated",
                ));
            }
            sqlx::query(
                "UPDATE providers
SET
    artifact_id = $2,
    version = $3,
    platform = $4,
    index_digest = $5,
    manifest_digest = $6,
    metadata_digest = $7,
    binary_digest = $8,
    metadata = $9,
    available_version = NULL, available_index_digest = NULL,
    available_discovered_at = NULL,
    last_update_error = NULL,
    updated_at = $10
    , selection_kind = $11, selection_reason = $12,
    update_policy
    = CASE WHEN $11 = 'activate' THEN update_policy ELSE 'manual' END
WHERE provider_id = $1
",
            )
            .bind(&command.provider_id)
            .bind(prepared.artifact_id)
            .bind(&command.version)
            .bind(&self.platform)
            .bind(&prepared.artifact.index_digest)
            .bind(&prepared.artifact.manifest_digest)
            .bind(&prepared.artifact.metadata_digest)
            .bind(&prepared.artifact.binary_digest)
            .bind(&prepared.artifact.metadata_value)
            .bind(command.updated_at)
            .bind(selection.kind())
            .bind(selection.reason())
            .execute(&mut *transaction)
            .await
            .map_err(internal_error)?;
            Ok(())
        }
        .await;
        if let Err(error) = staged {
            drop(transaction);
            self.discard_candidate(prepared.artifact_id).await;
            return Err(error);
        }

        transaction.commit().await.map_err(internal_error)?;
        self.provider(&command.provider_id).await
    }

    async fn authorize_activation(
        &self,
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        source_id: Uuid,
        provider_id: &str,
        version: &str,
        prepared: &PreparedArtifact,
    ) -> Result<(), ApplicationError> {
        ProviderIdentity::parse_for_source(provider_id, source_id).map_err(|_| {
            ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider source changed during staging",
            )
        })?;
        let (quarantined, revoked_at): (bool, Option<OffsetDateTime>) = sqlx::query_as(
            "SELECT restore_quarantined, revoked_at
FROM provider_sources WHERE id = $1 FOR SHARE
",
        )
        .bind(source_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_source_not_found)?;
        if revoked_at.is_some() {
            return Err(provider_source_revoked());
        }
        if quarantined {
            return Err(provider_source_restore_required());
        }
        self.validate_artifact_metadata(
            provider_id,
            version,
            &self.platform,
            prepared.artifact.metadata_value.clone(),
        )
        .map_err(internal_error)?;
        let inserted = sqlx::query(
            "INSERT INTO provider_installation_authorizations (
    artifact_id,
    provider_id,
    platform,
    index_digest,
    manifest_digest,
    metadata_digest,
    binary_digest,
    metadata
)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (
    artifact_id
) DO UPDATE SET
    artifact_id
    = excluded.artifact_id
WHERE provider_installation_authorizations.provider_id = excluded.provider_id
AND provider_installation_authorizations.platform = excluded.platform
AND provider_installation_authorizations.index_digest = excluded.index_digest
AND provider_installation_authorizations.manifest_digest
= excluded.manifest_digest
AND provider_installation_authorizations.metadata_digest
= excluded.metadata_digest
AND provider_installation_authorizations.binary_digest = excluded.binary_digest
AND provider_installation_authorizations.metadata = excluded.metadata
",
        )
        .bind(prepared.artifact_id)
        .bind(provider_id)
        .bind(&self.platform)
        .bind(&prepared.artifact.index_digest)
        .bind(&prepared.artifact.manifest_digest)
        .bind(&prepared.artifact.metadata_digest)
        .bind(&prepared.artifact.binary_digest)
        .bind(&prepared.artifact.metadata_value)
        .execute(&mut **transaction)
        .await
        .map_err(internal_error)?;
        if inserted.rows_affected() != 1 {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider installation authorization is immutable",
            ));
        }
        Ok(())
    }

    async fn change_policy(
        &self,
        command: &ChangeProviderUpdatePolicy,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let updated = sqlx::query_scalar::<_, String>(
            "UPDATE providers
SET update_policy = $2, updated_at = $3
WHERE provider_id = $1
RETURNING provider_id
",
        )
        .bind(&command.provider_id)
        .bind(command.update_policy)
        .bind(command.updated_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?;
        if updated.is_none() {
            return Err(provider_not_found());
        }
        self.provider(&command.provider_id).await
    }

    async fn record_update_error(
        &self,
        provider_id: &str,
        error: &str,
        updated_at: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE providers
SET last_update_error = $2, updated_at = $3
WHERE provider_id = $1
",
        )
        .bind(provider_id)
        .bind(error)
        .bind(updated_at)
        .execute(&self.pool)
        .await
        .map_err(internal_error)?;
        Ok(())
    }

    async fn remove_provider(&self, command: RemoveProvider) -> Result<(), ApplicationError> {
        let _lifecycle_lock = self
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        let artifact_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT artifact_id
FROM providers
WHERE provider_id = $1
FOR UPDATE
",
        )
        .bind(&command.provider_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_not_found)?;
        let in_use = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE provider_id = $1
)
",
        )
        .bind(&command.provider_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(internal_error)?;
        if in_use {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "This provider still has saved connections. To remove it, forget those connections first.",
            ));
        }
        sqlx::query(
            "DELETE FROM providers WHERE provider_id = $1
",
        )
        .bind(&command.provider_id)
        .execute(&mut *transaction)
        .await
        .map_err(internal_error)?;
        transaction.commit().await.map_err(internal_error)?;
        for path in [
            self.artifact_directory(artifact_id),
            self.runtime_root.join(artifact_id.to_string()),
        ] {
            if let Err(error) = remove_path_if_present(&path).await {
                tracing::warn!(%artifact_id, kind = ?error.kind(), "unable to clean up uninstalled provider");
            }
        }
        Ok(())
    }
}

impl ProviderRow {
    fn snapshot(self) -> Result<ProviderSnapshot, ApplicationError> {
        let available_update = match (
            self.available_version,
            self.available_index_digest,
            self.available_discovered_at,
        ) {
            (Some(version), Some(index_digest), Some(discovered_at)) => {
                Some(ProviderUpdateSnapshot {
                    version,
                    index_digest,
                    discovered_at,
                })
            }
            (None, None, None) => None,
            _ => return Err(internal_error("provider update state is inconsistent")),
        };
        Ok(ProviderSnapshot {
            provider_id: self.provider_id,
            source_id: self.source_id,
            publisher: self.publisher,
            name: self.metadata.name,
            description: self.metadata.description,
            version: self.version,
            platform: self.platform,
            index_digest: self.index_digest,
            binary_digest: self.binary_digest,
            update_policy: self.update_policy,
            available_update,
            last_update_error: self.last_update_error,
            installed_at: self.installed_at,
            updated_at: self.updated_at,
        })
    }
}

impl UpdateTargetRow {
    fn deployment(&self) -> ProviderDeployment {
        ProviderDeployment {
            artifact_id: self.artifact_id,
            generation: self.generation,
        }
    }
    fn source_snapshot(&self) -> Result<ProviderSourceSnapshot, ApplicationError> {
        self.source.clone().trusted_snapshot()
    }
}

#[cfg(test)]
mod tests;
