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
        provider_oci::{InspectedProviderArtifact, ProviderArtifactSource, PulledProviderArtifact},
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderRelease, ChangeProviderSourceChecks,
        ChangeProviderSourceTrust, ChangeProviderUpdatePolicy, InspectProviderRelease,
        InstallProvider, PreviousProviderRelease, ProviderApiFuture, ProviderDisplay,
        ProviderFuture, ProviderIdentity, ProviderInstallationSnapshot, ProviderLaunchError,
        ProviderLaunchResolver, ProviderLaunchTarget, ProviderMaintainerSnapshot,
        ProviderRegistryApi, ProviderReleaseCompatibility, ProviderReleaseInspectionSnapshot,
        ProviderSnapshot, ProviderSourceSnapshot, ProviderUpdatePolicy, ProviderUpdateSnapshot,
        RefreshProviderSource, RemoveProvider, RemoveProviderSource, TrustProviderSource,
    },
};
use artifacts::artifact_matches;
use sources::{SourceRow, provider_source_restore_required, provider_source_revoked};
use support::*;

pub(crate) const RESTORE_REFRESH_REQUIRED: &str = "Refresh this provider source after a restore.";
const PROVIDER_EXECUTABLE: &str = "provider";

#[derive(Clone)]
pub struct PostgresProviderRegistry {
    pool: PgPool,
    persistent_root: PathBuf,
    runtime_root: PathBuf,
    artifact_source: Arc<dyn ProviderArtifactSource>,
    platform: String,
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
    publisher: Option<String>,
}

#[derive(FromRow)]
struct ProviderRow {
    provider_id: String,
    source_id: Uuid,
    update_policy: ProviderUpdatePolicy,
    available_version: Option<String>,
    available_index_digest: Option<String>,
    available_discovered_at: Option<OffsetDateTime>,
    last_update_error: Option<String>,
    updated_at: OffsetDateTime,
    version: String,
    platform: String,
    index_digest: String,
    binary_digest: String,
    #[sqlx(json)]
    metadata: ProviderDisplay,
    publisher: Option<String>,
    installed_at: OffsetDateTime,
    previous_version: Option<String>,
    previous_index_digest: Option<String>,
    previous_metadata: Option<Value>,
}

#[derive(FromRow)]
struct InstalledReleaseRow {
    artifact_id: Uuid,
    previous_artifact_id: Option<Uuid>,
    update_policy: ProviderUpdatePolicy,
    available_version: Option<String>,
    available_index_digest: Option<String>,
    version: String,
    platform: String,
    index_digest: String,
    binary_digest: String,
    verified_publisher: Option<String>,
    #[sqlx(flatten)]
    source: SourceRow,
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
        }
    }

    async fn providers(
        &self,
        provider_id: Option<&str>,
    ) -> Result<Vec<ProviderSnapshot>, ApplicationError> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT
    provider.provider_id,
    provider.source_id,
    provider.update_policy,
    provider.available_version,
    provider.available_index_digest,
    provider.available_discovered_at,
    provider.last_update_error,
    provider.updated_at,
    installation.version,
    installation.platform,
    installation.index_digest,
    installation.binary_digest,
    installation.metadata,
    installation.publisher,
    installation.installed_at,
    previous.version AS previous_version,
    previous.index_digest AS previous_index_digest,
    previous.metadata AS previous_metadata
FROM providers provider
JOIN
    provider_installations installation
    ON installation.artifact_id = provider.artifact_id
LEFT JOIN
    provider_installations previous
    ON previous.artifact_id = provider.previous_artifact_id
WHERE $1::TEXT IS NULL OR provider.provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?
        .into_iter()
        .map(|row| self.snapshot(row))
        .collect()
    }

    async fn provider(&self, provider_id: &str) -> Result<ProviderSnapshot, ApplicationError> {
        self.providers(Some(provider_id))
            .await?
            .pop()
            .ok_or_else(provider_not_found)
    }

    fn snapshot(&self, row: ProviderRow) -> Result<ProviderSnapshot, ApplicationError> {
        let available_update = match (
            row.available_version,
            row.available_index_digest,
            row.available_discovered_at,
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
        let previous_release = match (
            row.previous_version,
            row.previous_index_digest,
            row.previous_metadata,
        ) {
            (Some(version), Some(index_digest), Some(metadata)) => Some(PreviousProviderRelease {
                compatible: self
                    .validate_artifact_metadata(&row.provider_id, &version, metadata)
                    .is_ok(),
                version,
                index_digest,
            }),
            _ => None,
        };
        Ok(ProviderSnapshot {
            provider_id: row.provider_id,
            source_id: row.source_id,
            publisher: row.publisher,
            name: row.metadata.name,
            icon: row.metadata.icon.is_some(),
            description: row.metadata.description,
            version: row.version,
            platform: row.platform,
            index_digest: row.index_digest,
            binary_digest: row.binary_digest,
            update_policy: row.update_policy,
            available_update,
            previous_release,
            last_update_error: row.last_update_error,
            installed_at: row.installed_at,
            updated_at: row.updated_at,
        })
    }

    async fn installed_release(
        &self,
        provider_id: &str,
    ) -> Result<InstalledReleaseRow, ApplicationError> {
        sqlx::query_as::<_, InstalledReleaseRow>(
            "SELECT
    provider.artifact_id,
    provider.previous_artifact_id,
    provider.update_policy,
    provider.available_version,
    provider.available_index_digest,
    installation.version,
    installation.platform,
    installation.index_digest,
    installation.binary_digest,
    installation.publisher AS verified_publisher,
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
FROM providers provider
JOIN
    provider_installations installation
    ON installation.artifact_id = provider.artifact_id
JOIN provider_sources source ON source.id = provider.source_id
WHERE provider.provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_not_found)
    }

    async fn commit_install(
        &self,
        command: InstallProvider,
        prepared: PreparedArtifact,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        let staged: Result<(), ApplicationError> = async {
            self.authorize_source(&mut transaction, command.source_id)
                .await?;
            sqlx::query(
                "INSERT INTO providers (
    provider_id, source_id, artifact_id, update_policy, updated_at
) VALUES ($1, $2, $3, $4, $5)
",
            )
            .bind(&command.provider_id)
            .bind(command.source_id)
            .bind(prepared.artifact_id)
            .bind(command.update_policy)
            .bind(command.installed_at)
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                if has_database_code(&error, "23505") {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderAlreadyInstalled,
                        "this provider identity is already installed",
                    )
                } else {
                    internal_error(error)
                }
            })?;
            self.record_installation(
                &mut transaction,
                &command.provider_id,
                &prepared,
                false,
                command.installed_at,
            )
            .await
        }
        .await;
        if let Err(error) = staged {
            drop(transaction);
            self.remove_artifact(prepared.artifact_id).await;
            return Err(error);
        }

        transaction.commit().await.map_err(internal_error)?;
        self.provider(&command.provider_id).await
    }

    async fn commit_release(
        &self,
        command: ChangeProviderRelease,
        current: InstalledReleaseRow,
        prepared: PreparedArtifact,
        expected_connections: Vec<(Uuid, i64)>,
        automatic: bool,
        update_policy: ProviderUpdatePolicy,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        let staged: Result<(), ApplicationError> = async {
            self.authorize_source(&mut transaction, current.source.id)
                .await?;
            let artifact_id: Uuid = sqlx::query_scalar(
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
            if artifact_id != current.artifact_id {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "provider changed while its release was being prepared",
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
                    "connections changed while the provider release was being validated",
                ));
            }
            self.record_installation(
                &mut transaction,
                &command.provider_id,
                &prepared,
                automatic,
                command.changed_at,
            )
            .await?;
            sqlx::query(
                "UPDATE providers
SET
    artifact_id = $2,
    previous_artifact_id = artifact_id,
    update_policy = $3,
    available_version = NULL,
    available_index_digest = NULL,
    available_discovered_at = NULL,
    last_update_error = NULL,
    updated_at = $4
WHERE provider_id = $1
",
            )
            .bind(&command.provider_id)
            .bind(prepared.artifact_id)
            .bind(update_policy)
            .bind(command.changed_at)
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                if has_database_code(&error, "55000") {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderConflict,
                        "Trakkin is checking one of this provider's accounts for libraries. Try again when it has finished.",
                    )
                } else {
                    internal_error(error)
                }
            })?;
            Ok(())
        }
        .await;
        if let Err(error) = staged {
            drop(transaction);
            self.remove_artifact(prepared.artifact_id).await;
            return Err(error);
        }

        transaction.commit().await.map_err(internal_error)?;
        if let Some(artifact_id) = current.previous_artifact_id {
            self.remove_artifact(artifact_id).await;
        }
        self.provider(&command.provider_id).await
    }

    async fn authorize_source(
        &self,
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        source_id: Uuid,
    ) -> Result<(), ApplicationError> {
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
        Ok(())
    }

    async fn record_installation(
        &self,
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        provider_id: &str,
        prepared: &PreparedArtifact,
        automatic: bool,
        installed_at: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            "INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, publisher, automatic, installed_at
) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
",
        )
        .bind(prepared.artifact_id)
        .bind(provider_id)
        .bind(prepared.artifact.metadata.version.to_string())
        .bind(&self.platform)
        .bind(&prepared.artifact.index_digest)
        .bind(&prepared.artifact.binary_digest)
        .bind(&prepared.artifact.metadata_value)
        .bind(&prepared.publisher)
        .bind(automatic)
        .bind(installed_at)
        .execute(&mut **transaction)
        .await
        .map_err(internal_error)?;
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
        let (artifact_id, previous_artifact_id): (Uuid, Option<Uuid>) = sqlx::query_as(
            "SELECT artifact_id, previous_artifact_id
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
        for artifact_id in [Some(artifact_id), previous_artifact_id]
            .into_iter()
            .flatten()
        {
            self.remove_artifact(artifact_id).await;
        }
        Ok(())
    }
}

#[cfg(all(test, unix, feature = "embedded-database"))]
mod tests;
