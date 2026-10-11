mod api;
mod artifacts;
mod cache;
mod lifecycle;
mod sources;
mod support;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use semver::Version;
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
        ChangeProviderSourceTrust, InspectProviderRelease, InstallProvider, ProviderApiFuture,
        ProviderDisplay, ProviderFuture, ProviderIdentity, ProviderLaunchError,
        ProviderLaunchResolver, ProviderLaunchTarget, ProviderMaintainerSnapshot,
        ProviderRegistryApi, ProviderReleaseCompatibility, ProviderReleaseInspectionSnapshot,
        ProviderSnapshot, ProviderSourceSnapshot, RefreshProviderSource, RemoveProvider,
        RemoveProviderSource, TrustProviderSource,
    },
};
use artifacts::{artifact_matches, remove_path_if_present};
use sources::provider_source_revoked;
use support::*;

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
}

struct PreparedArtifact {
    artifact_id: Uuid,
    artifact: PulledProviderArtifact,
}

#[derive(FromRow)]
struct ProviderRow {
    provider_id: String,
    source_id: Uuid,
    #[sqlx(json)]
    metadata: ProviderDisplay,
    version: String,
    platform: String,
    index_digest: String,
    binary_digest: String,
    installed_at: OffsetDateTime,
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

    async fn providers(&self) -> Result<Vec<ProviderSnapshot>, ApplicationError> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT
    provider_id, source_id, metadata,
    version, platform, index_digest,
    binary_digest,
    installed_at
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
    version, platform, index_digest,
    binary_digest,
    installed_at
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
    manifest_digest, metadata_digest, binary_digest, metadata,
    installed_at
) VALUES (
    $1, $2, $3, $4, $5, $6,
    $7, $8, $9, $10, $11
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
        let revoked_at: Option<OffsetDateTime> = sqlx::query_scalar(
            "SELECT revoked_at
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
        self.validate_artifact_metadata(
            provider_id,
            version,
            &self.platform,
            prepared.artifact.metadata_value.clone(),
        )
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
                "This provider still has saved connections. To remove it, remove those connections first.",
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
        Ok(ProviderSnapshot {
            provider_id: self.provider_id,
            source_id: self.source_id,
            name: self.metadata.name,
            description: self.metadata.description,
            version: self.version,
            platform: self.platform,
            index_digest: self.index_digest,
            binary_digest: self.binary_digest,
            installed_at: self.installed_at,
        })
    }
}

#[cfg(test)]
mod tests;
