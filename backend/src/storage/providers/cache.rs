use std::{collections::HashSet, fs::OpenOptions, path::PathBuf};

use semver::Version;
use serde_json::Value;
use sqlx::FromRow;
use trakkin_provider_release::ProviderMetadata;
use uuid::Uuid;

use super::{
    PROVIDER_EXECUTABLE, ProviderStore,
    artifacts::{
        artifact_matches, ensure_plain_directory, remove_path_if_present, reset_directory,
        set_executable_permissions,
    },
    support::{internal_error, invalid_artifact},
};
use crate::{
    adapters::provider_oci::ArtifactMetadata,
    error::ApplicationError,
    models::providers::{
        ProviderFuture, ProviderIdentity, ProviderLaunchError, ProviderLaunchResolver,
        ProviderLaunchTarget,
    },
};

const RELEASE_DAMAGED: &str =
    "The installed release is missing or damaged. Refresh its source to download it again.";

pub(crate) struct ProviderLifecycleLock {
    _file: std::fs::File,
}

#[derive(FromRow)]
struct StoredArtifactRow {
    artifact_id: Uuid,
    provider_id: String,
    platform: String,
    binary_digest: String,
    active: bool,
}

#[derive(FromRow)]
struct LaunchArtifactRow {
    artifact_id: Uuid,
    version: String,
    platform: String,
    binary_digest: String,
    metadata: Value,
    trusted: bool,
}

impl ProviderStore {
    pub async fn reconcile(&self) -> Result<(), ApplicationError> {
        let _lifecycle_lock = self
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        reset_directory(&self.persistent_root.join("staging"))
            .await
            .map_err(internal_error)?;
        reset_directory(&self.runtime_root)
            .await
            .map_err(internal_error)?;

        let rows = sqlx::query_as::<_, StoredArtifactRow>(
            r#"
SELECT
    installation.artifact_id,
    installation.provider_id,
    installation.platform,
    installation.binary_digest,
    installation.artifact_id = provider.artifact_id AS active
FROM provider_installations installation
JOIN providers provider ON provider.provider_id = installation.provider_id
WHERE
    installation.artifact_id
    IN (provider.artifact_id, provider.previous_artifact_id)
"#,
        )
        .fetch_all(&self.pool)
        .await?;
        let mut usable = HashSet::new();
        let mut damaged_providers = Vec::new();
        for row in rows {
            if self
                .artifact_usable(row.artifact_id, &row.platform, &row.binary_digest)
                .await
                .map_err(internal_error)?
            {
                usable.insert(row.artifact_id);
            } else if row.active {
                damaged_providers.push(row.provider_id);
            }
        }
        sqlx::query(
            r#"
UPDATE providers SET
    last_update_error = CASE WHEN provider_id = any($1) THEN $2 END
WHERE
    (provider_id = any($1) AND last_update_error IS DISTINCT FROM $2)
    OR (provider_id <> all($1) AND last_update_error = $2)
"#,
        )
        .bind(&damaged_providers)
        .bind(RELEASE_DAMAGED)
        .execute(&self.pool)
        .await?;

        let artifacts = self.persistent_root.join("artifacts");
        ensure_plain_directory(&artifacts)
            .await
            .map_err(internal_error)?;
        let mut entries = tokio::fs::read_dir(&artifacts)
            .await
            .map_err(internal_error)?;
        while let Some(entry) = entries.next_entry().await.map_err(internal_error)? {
            let keep = entry
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok())
                .is_some_and(|artifact_id| usable.contains(&artifact_id));
            if !keep {
                remove_path_if_present(&entry.path())
                    .await
                    .map_err(internal_error)?;
            }
        }
        Ok(())
    }

    pub(crate) async fn resolve(
        &self,
        provider_id: &str,
    ) -> Result<ProviderLaunchTarget, ProviderLaunchError> {
        let _lifecycle_lock = self
            .acquire_lifecycle_lock()
            .await
            .map_err(|error| ProviderLaunchError::Registry(error.to_string()))?;
        let row = sqlx::query_as::<_, LaunchArtifactRow>(
            r#"
SELECT
    installation.artifact_id,
    installation.version,
    installation.platform,
    installation.binary_digest,
    installation.metadata,
    source.revoked_at IS NULL AND NOT source.restore_quarantined AS trusted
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
        .await
        .map_err(|error| ProviderLaunchError::Registry(error.to_string()))?
        .ok_or_else(|| ProviderLaunchError::NotInstalled(provider_id.to_owned()))?;
        if !row.trusted {
            return Err(invalid_artifact(
                provider_id,
                "This source does not have permission to run providers.",
            ));
        }
        self.validate_artifact_metadata(provider_id, &row.version, row.metadata)
            .map_err(|reason| invalid_artifact(provider_id, reason))?;
        if !self
            .artifact_usable(row.artifact_id, &row.platform, &row.binary_digest)
            .await?
        {
            return Err(invalid_artifact(provider_id, RELEASE_DAMAGED));
        }
        let working_directory = self
            .materialize(row.artifact_id, &row.binary_digest, provider_id)
            .await?;
        let identity = ProviderIdentity::parse(provider_id)
            .map_err(|_| invalid_artifact(provider_id, "The provider ID is missing its source."))?;
        Ok(ProviderLaunchTarget {
            provider_id: provider_id.to_owned(),
            published_id: identity.published_id,
            version: row.version,
            artifact_id: row.artifact_id,
            executable: working_directory.join(PROVIDER_EXECUTABLE),
            working_directory,
        })
    }

    pub(super) fn validate_artifact_metadata(
        &self,
        provider_id: &str,
        version: &str,
        metadata: Value,
    ) -> Result<(), String> {
        let version = Version::parse(version).map_err(|error| error.to_string())?;
        let metadata = serde_json::from_value::<ProviderMetadata>(metadata)
            .map_err(|error| error.to_string())?;
        let identity = ProviderIdentity::parse(provider_id).map_err(|error| error.to_string())?;
        metadata
            .validate_release(&identity.published_id, &version, &self.platform)
            .and_then(|()| metadata.compatibility(true).require_compatible())
            .map_err(|error| error.message)
    }

    async fn materialize(
        &self,
        artifact_id: Uuid,
        binary_digest: &str,
        provider_id: &str,
    ) -> Result<PathBuf, ProviderLaunchError> {
        let destination = self.runtime_root.join(artifact_id.to_string());
        if artifact_matches(&destination, binary_digest).await? {
            return Ok(destination);
        }
        remove_path_if_present(&destination).await?;
        ensure_plain_directory(&self.runtime_root).await?;
        let staging = self.runtime_root.join(format!("{artifact_id}.staging"));
        remove_path_if_present(&staging).await?;
        tokio::fs::create_dir(&staging).await?;
        let executable = staging.join(PROVIDER_EXECUTABLE);
        tokio::fs::copy(
            self.artifact_directory(artifact_id)
                .join(PROVIDER_EXECUTABLE),
            &executable,
        )
        .await?;
        set_executable_permissions(&executable).await?;
        if !artifact_matches(&staging, binary_digest).await? {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            return Err(invalid_artifact(
                provider_id,
                "The provider executable failed verification.",
            ));
        }
        tokio::fs::rename(&staging, &destination).await?;
        Ok(destination)
    }

    pub(crate) async fn acquire_lifecycle_lock(
        &self,
    ) -> Result<ProviderLifecycleLock, std::io::Error> {
        ensure_plain_directory(&self.persistent_root).await?;
        let lock_path = self.persistent_root.join(".lifecycle.lock");
        let start = tokio::time::Instant::now();
        loop {
            let lock_path = lock_path.clone();
            let lock = tokio::task::spawn_blocking(move || {
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(lock_path)?;
                match file.try_lock() {
                    Ok(()) => Ok(Some(ProviderLifecycleLock { _file: file })),
                    Err(std::fs::TryLockError::WouldBlock) => Ok(None),
                    Err(std::fs::TryLockError::Error(error)) => Err(error),
                }
            })
            .await
            .map_err(std::io::Error::other)??;
            if let Some(lock) = lock {
                tracing::debug!(
                    wait_ms = start.elapsed().as_millis(),
                    "acquired provider lifecycle lock"
                );
                return Ok(lock);
            }
            if start.elapsed() >= std::time::Duration::from_secs(30) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "provider lifecycle busy",
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    pub(crate) fn artifact_directory(&self, artifact_id: Uuid) -> PathBuf {
        self.persistent_root
            .join("artifacts")
            .join(artifact_id.to_string())
    }
}

impl ProviderLaunchResolver for ProviderStore {
    fn resolve_provider(&self, provider_id: &str) -> ProviderFuture<'_, ProviderLaunchTarget> {
        let provider_id = provider_id.to_owned();
        Box::pin(async move { self.resolve(&provider_id).await })
    }
}
