mod artifacts;
mod cache;
mod releases;
mod sources;
mod support;

pub(crate) use artifacts::artifact_matches;
pub(crate) use sources::{UpdateCandidate, provider_source_restore_required};
pub(crate) use support::internal_error;

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use self::{
    sources::{SourceRow, provider_source_revoked},
    support::{has_database_code, host_platform, provider_not_found, provider_source_not_found},
};
use crate::{
    adapters::provider_oci::{ProviderArtifactSource, PulledProviderArtifact},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        ChangeProviderRelease, ChangeProviderUpdatePolicy, InstallProvider,
        PreviousProviderRelease, Provider, ProviderDisplay, ProviderUpdate, ProviderUpdatePolicy,
        RemoveProvider,
    },
};

pub(crate) const RESTORE_REFRESH_REQUIRED: &str = "Refresh this provider source after a restore.";
pub(crate) const PROVIDER_EXECUTABLE: &str = "provider";

#[derive(Clone)]
pub struct ProviderStore {
    pool: PgPool,
    pub(crate) persistent_root: PathBuf,
    pub(crate) runtime_root: PathBuf,
    pub(crate) artifact_source: Arc<dyn ProviderArtifactSource>,
    pub(crate) platform: String,
}

pub(crate) struct PreparedArtifact {
    pub(crate) artifact_id: Uuid,
    pub(crate) artifact: PulledProviderArtifact,
    pub(crate) publisher: Option<String>,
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
pub(crate) struct InstalledReleaseRow {
    pub(crate) artifact_id: Uuid,
    pub(crate) previous_artifact_id: Option<Uuid>,
    pub(crate) update_policy: ProviderUpdatePolicy,
    pub(crate) available_version: Option<String>,
    pub(crate) available_index_digest: Option<String>,
    pub(crate) version: String,
    pub(crate) platform: String,
    pub(crate) index_digest: String,
    pub(crate) binary_digest: String,
    pub(crate) verified_publisher: Option<String>,
    #[sqlx(flatten)]
    pub(crate) source: SourceRow,
}

impl ProviderStore {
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

    pub(crate) fn with_mirrors(mut self, mirrors: BTreeMap<String, String>) -> Self {
        if !mirrors.is_empty() {
            self.artifact_source =
                Arc::new(crate::adapters::provider_oci::OciProviderSource::with_mirrors(mirrors));
        }
        self
    }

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

    pub(crate) async fn providers(
        &self,
        provider_id: Option<&str>,
    ) -> Result<Vec<Provider>, ApplicationError> {
        sqlx::query_as::<_, ProviderRow>(
            r#"
SELECT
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
WHERE $1::text IS NULL OR provider.provider_id = $1
"#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|row| self.snapshot(row))
        .collect()
    }

    pub(crate) async fn provider(&self, provider_id: &str) -> Result<Provider, ApplicationError> {
        self.providers(Some(provider_id))
            .await?
            .pop()
            .ok_or_else(provider_not_found)
    }

    fn snapshot(&self, row: ProviderRow) -> Result<Provider, ApplicationError> {
        let available_update = match (
            row.available_version,
            row.available_index_digest,
            row.available_discovered_at,
        ) {
            (Some(version), Some(index_digest), Some(discovered_at)) => Some(ProviderUpdate {
                version,
                index_digest,
                discovered_at,
            }),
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
        Ok(Provider {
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

    pub(crate) async fn installed_release(
        &self,
        provider_id: &str,
    ) -> Result<InstalledReleaseRow, ApplicationError> {
        sqlx::query_as::<_, InstalledReleaseRow>(
            r#"
SELECT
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
    source.check_interval_minutes,
    source.last_checked_at,
    source.next_check_at,
    source.last_error
FROM providers provider
JOIN
    provider_installations installation
    ON installation.artifact_id = provider.artifact_id
JOIN provider_sources source ON source.id = provider.source_id
WHERE provider.provider_id = $1
"#,
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(provider_not_found)
    }

    pub(crate) async fn commit_install(
        &self,
        command: InstallProvider,
        prepared: PreparedArtifact,
    ) -> Result<Provider, ApplicationError> {
        let mut tx = self.pool.begin().await?;
        let staged: Result<(), ApplicationError> = async {
            self.authorize_source(&mut tx, command.source_id).await?;
            sqlx::query(
                r#"
INSERT INTO providers (
    provider_id, source_id, artifact_id, update_policy, updated_at
) VALUES ($1, $2, $3, $4, current_timestamp)
"#,
            )
            .bind(&command.provider_id)
            .bind(command.source_id)
            .bind(prepared.artifact_id)
            .bind(command.update_policy)
            .execute(&mut *tx)
            .await
            .map_err(|error| {
                if has_database_code(&error, "23505") {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderAlreadyInstalled,
                        "This provider is already installed.",
                    )
                } else {
                    ApplicationError::from(error)
                }
            })?;
            self.record_installation(&mut tx, &command.provider_id, &prepared, false)
                .await
        }
        .await;
        if let Err(error) = staged {
            drop(tx);
            self.remove_artifact(prepared.artifact_id).await;
            return Err(error);
        }

        tx.commit().await?;
        self.provider(&command.provider_id).await
    }

    pub(crate) async fn commit_release(
        &self,
        command: ChangeProviderRelease,
        current: InstalledReleaseRow,
        prepared: PreparedArtifact,
        expected_connections: Vec<(Uuid, i64)>,
        automatic: bool,
        update_policy: ProviderUpdatePolicy,
    ) -> Result<Provider, ApplicationError> {
        let mut tx = self.pool.begin().await?;
        let staged: Result<(), ApplicationError> = async {
            self.authorize_source(&mut tx, current.source.id)
                .await?;
            let artifact_id: Uuid = sqlx::query_scalar(
                r#"
SELECT artifact_id
FROM providers
WHERE provider_id = $1
FOR UPDATE
"#,
            )
            .bind(&command.provider_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(provider_not_found)?;
            if artifact_id != current.artifact_id {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "The provider changed while its release was being prepared.",
                ));
            }
            let connections: Vec<(Uuid, i64)> = sqlx::query_as(
                r#"
SELECT connection.id, connection.execution_revision
FROM connections connection
WHERE
    connection.provider_id = $1
    AND connection.status = 'ready'
ORDER BY connection.id FOR SHARE OF connection
"#,
            )
            .bind(&command.provider_id)
            .fetch_all(&mut *tx)
            .await?;
            if connections != expected_connections {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "The provider's connections changed during validation.",
                ));
            }
            self.record_installation(
                &mut tx,
                &command.provider_id,
                &prepared,
                automatic,
            )
            .await?;
            sqlx::query(
                r#"
UPDATE providers
SET
    artifact_id = $2,
    previous_artifact_id = artifact_id,
    update_policy = $3,
    available_version = NULL,
    available_index_digest = NULL,
    available_discovered_at = NULL,
    last_update_error = NULL,
    updated_at = current_timestamp
WHERE provider_id = $1
"#,
            )
            .bind(&command.provider_id)
            .bind(prepared.artifact_id)
            .bind(update_policy)
            .execute(&mut *tx)
            .await
            .map_err(|error| {
                if has_database_code(&error, "55000") {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderConflict,
                        "Trakkin is checking one of this provider's accounts for libraries. Try again when it has finished.",
                    )
                } else {
                    ApplicationError::from(error)
                }
            })?;
            Ok(())
        }
        .await;
        if let Err(error) = staged {
            drop(tx);
            self.remove_artifact(prepared.artifact_id).await;
            return Err(error);
        }

        tx.commit().await?;
        if let Some(artifact_id) = current.previous_artifact_id {
            self.remove_artifact(artifact_id).await;
        }
        self.provider(&command.provider_id).await
    }

    pub(crate) async fn authorize_source(
        &self,
        tx: &mut PgConnection,
        source_id: Uuid,
    ) -> Result<(), ApplicationError> {
        let (quarantined, revoked_at): (bool, Option<OffsetDateTime>) = sqlx::query_as(
            r#"
SELECT restore_quarantined, revoked_at
FROM provider_sources WHERE id = $1 FOR SHARE
"#,
        )
        .bind(source_id)
        .fetch_optional(&mut *tx)
        .await?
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
        tx: &mut PgConnection,
        provider_id: &str,
        prepared: &PreparedArtifact,
        automatic: bool,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, publisher, automatic, installed_at
) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, current_timestamp)
"#,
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
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    pub(crate) async fn change_policy(
        &self,
        command: &ChangeProviderUpdatePolicy,
    ) -> Result<Provider, ApplicationError> {
        let updated = sqlx::query_scalar::<_, String>(
            r#"
UPDATE providers
SET update_policy = $2, updated_at = current_timestamp
WHERE provider_id = $1
RETURNING provider_id
"#,
        )
        .bind(&command.provider_id)
        .bind(command.update_policy)
        .fetch_optional(&self.pool)
        .await?;
        if updated.is_none() {
            return Err(provider_not_found());
        }
        self.provider(&command.provider_id).await
    }

    pub(crate) async fn record_update_error(
        &self,
        provider_id: &str,
        error: &str,
        updated_at: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE providers
SET last_update_error = $2, updated_at = $3
WHERE provider_id = $1
"#,
        )
        .bind(provider_id)
        .bind(error)
        .bind(updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn delete(&self, command: RemoveProvider) -> Result<(), ApplicationError> {
        let _lifecycle_lock = self
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let mut tx = self.pool.begin().await?;
        let (artifact_id, previous_artifact_id): (Uuid, Option<Uuid>) = sqlx::query_as(
            r#"
SELECT artifact_id, previous_artifact_id
FROM providers
WHERE provider_id = $1
FOR UPDATE
"#,
        )
        .bind(&command.provider_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(provider_not_found)?;
        let in_use = sqlx::query_scalar::<_, bool>(
            r#"
SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE provider_id = $1
)
"#,
        )
        .bind(&command.provider_id)
        .fetch_one(&mut *tx)
        .await?;
        if in_use {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "This provider still has saved connections. To remove it, forget those connections first.",
            ));
        }
        sqlx::query("DELETE FROM providers WHERE provider_id = $1")
            .bind(&command.provider_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        for artifact_id in [Some(artifact_id), previous_artifact_id]
            .into_iter()
            .flatten()
        {
            self.remove_artifact(artifact_id).await;
        }
        Ok(())
    }
}
