use std::{collections::HashSet, fs::OpenOptions, path::PathBuf};

use semver::Version;
use serde_json::Value;
use sqlx::FromRow;
use trakkin_provider_release::ProviderMetadata;
use uuid::Uuid;

use super::{
    PROVIDER_EXECUTABLE, PostgresProviderRegistry,
    artifacts::{
        artifact_matches, ensure_plain_directory, remove_path_if_present, reset_directory,
        set_executable_permissions,
    },
    support::{internal_error, invalid_artifact},
};
use crate::{
    adapters::provider_oci::ArtifactMetadata,
    error::ApplicationError,
    models::providers::{ProviderIdentity, ProviderLaunchError, ProviderLaunchTarget},
};

pub(crate) struct ProviderLifecycleLock {
    _file: std::fs::File,
}

#[derive(FromRow)]
struct CachedArtifactRow {
    artifact_id: Uuid,
    provider_id: String,
    version: String,
    platform: String,
    binary_digest: String,
    metadata: Value,
}

#[derive(FromRow)]
struct LaunchArtifactRow {
    #[sqlx(flatten)]
    artifact: CachedArtifactRow,
    trusted: bool,
}

impl PostgresProviderRegistry {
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

        let rows = sqlx::query_as::<_, CachedArtifactRow>(
            "SELECT artifact_id, provider_id, version, platform, binary_digest, metadata
FROM providers
",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?;
        let mut verified_bytes = HashSet::new();
        let mut invalid_providers = Vec::new();
        for row in rows {
            let intact = artifact_matches(
                &self.artifact_directory(row.artifact_id),
                &row.binary_digest,
            )
            .await
            .map_err(internal_error)?;
            if intact {
                verified_bytes.insert(row.artifact_id);
            }
            if !intact
                || self
                    .parse_artifact_metadata(
                        &row.provider_id,
                        &row.version,
                        &row.platform,
                        row.metadata,
                    )
                    .is_err()
            {
                invalid_providers.push(row.provider_id);
            }
        }
        sqlx::query(
            "UPDATE providers SET
    last_update_error = CASE WHEN provider_id = ANY($1) THEN $2 END
WHERE
    (provider_id = ANY($1) AND last_update_error IS DISTINCT FROM $2)
    OR (provider_id <> ALL($1) AND last_update_error = $2)
",
        )
        .bind(&invalid_providers)
        .bind("Installed artifact is missing or invalid; restore the exact selected release")
        .execute(&self.pool)
        .await
        .map_err(internal_error)?;

        let retained = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT artifact_id, binary_digest FROM provider_installations",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?;
        for (id, digest) in retained {
            if !verified_bytes.contains(&id)
                && artifact_matches(&self.artifact_directory(id), &digest)
                    .await
                    .map_err(internal_error)?
            {
                verified_bytes.insert(id);
            }
        }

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
                .is_some_and(|artifact_id| verified_bytes.contains(&artifact_id));
            if !keep {
                remove_path_if_present(&entry.path())
                    .await
                    .map_err(internal_error)?;
            }
        }
        Ok(())
    }

    pub(super) async fn resolve(
        &self,
        provider_id: &str,
    ) -> Result<ProviderLaunchTarget, ProviderLaunchError> {
        let row = sqlx::query_as::<_, LaunchArtifactRow>(
            "SELECT
    p.artifact_id,
    p.provider_id,
    p.version,
    p.platform,
    p.binary_digest,
    p.metadata,
    (
        s.id IS NOT NULL AND s.revoked_at IS NULL AND NOT s.restore_quarantined
    ) AS trusted
FROM providers p LEFT JOIN provider_sources s ON s.id = p.source_id
WHERE p.provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| ProviderLaunchError::Registry(error.to_string()))?
        .ok_or_else(|| ProviderLaunchError::NotInstalled(provider_id.to_owned()))?;
        if !row.trusted {
            return Err(invalid_artifact(
                provider_id,
                "provider source execution trust is not active",
            ));
        }
        let target = self.launch_target(row.artifact).await?;
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS(
    SELECT 1 FROM providers p
    JOIN provider_sources s ON s.id = p.source_id
    JOIN
        provider_deployments d
        ON d.provider_id = p.provider_id AND d.artifact_id = p.artifact_id
    JOIN
        provider_installation_authorizations a
        ON a.artifact_id = p.artifact_id AND a.provider_id = p.provider_id
    WHERE
        p.provider_id = $1
        AND p.artifact_id = $2
        AND s.revoked_at IS NULL
        AND NOT s.restore_quarantined
        AND a.index_digest = p.index_digest
        AND a.manifest_digest = p.manifest_digest
        AND a.metadata_digest = p.metadata_digest
        AND a.binary_digest = p.binary_digest
        AND a.platform = p.platform
        AND a.metadata = p.metadata
)",
        )
        .bind(provider_id)
        .bind(target.artifact_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|error| ProviderLaunchError::Registry(error.to_string()))?;
        if !current {
            return Err(invalid_artifact(
                provider_id,
                "provider authorization changed before launch",
            ));
        }
        Ok(target)
    }

    async fn launch_target(
        &self,
        row: CachedArtifactRow,
    ) -> Result<ProviderLaunchTarget, ProviderLaunchError> {
        self.validate_artifact_metadata(
            &row.provider_id,
            &row.version,
            &row.platform,
            row.metadata,
        )
        .map_err(|reason| invalid_artifact(&row.provider_id, reason))?;
        let working_directory = self
            .materialize(row.artifact_id, &row.binary_digest, &row.provider_id)
            .await?;
        Ok(ProviderLaunchTarget {
            published_id: ProviderIdentity::parse(&row.provider_id)
                .map_err(|_| {
                    invalid_artifact(
                        &row.provider_id,
                        "provider identity is not source-qualified",
                    )
                })?
                .published_id,
            provider_id: row.provider_id,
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
        platform: &str,
        metadata: Value,
    ) -> Result<(), String> {
        self.parse_artifact_metadata(provider_id, version, platform, metadata)?
            .compatibility(true)
            .require_compatible()
            .map_err(|error| error.message)
    }

    fn parse_artifact_metadata(
        &self,
        provider_id: &str,
        version: &str,
        platform: &str,
        metadata: Value,
    ) -> Result<ProviderMetadata, String> {
        if platform != self.platform {
            return Err("provider platform does not match this host".to_owned());
        }
        let version = Version::parse(version).map_err(|error| error.to_string())?;
        let metadata = serde_json::from_value::<ProviderMetadata>(metadata)
            .map_err(|error| error.to_string())?;
        let identity = ProviderIdentity::parse(provider_id).map_err(|error| error.to_string())?;
        metadata
            .validate(&identity.published_id, &version, platform)
            .map_err(|error| error.message)?;
        Ok(metadata)
    }

    async fn materialize(
        &self,
        artifact_id: Uuid,
        binary_digest: &str,
        provider_id: &str,
    ) -> Result<PathBuf, ProviderLaunchError> {
        let _lifecycle_lock = self
            .acquire_lifecycle_lock()
            .await
            .map_err(|error| ProviderLaunchError::Registry(error.to_string()))?;
        let source = self.artifact_directory(artifact_id);
        if !artifact_matches(&source, binary_digest).await? {
            return Err(invalid_artifact(
                provider_id,
                "provider binary does not match its database record",
            ));
        }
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
        tokio::fs::copy(source.join(PROVIDER_EXECUTABLE), &executable).await?;
        set_executable_permissions(&executable).await?;
        if !artifact_matches(&staging, binary_digest).await? {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            return Err(invalid_artifact(
                provider_id,
                "materialized provider binary failed verification",
            ));
        }
        tokio::fs::rename(&staging, &destination).await?;
        Ok(destination)
    }

    pub(super) async fn acquire_lifecycle_lock(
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

    pub(super) fn artifact_directory(&self, artifact_id: Uuid) -> PathBuf {
        self.persistent_root
            .join("artifacts")
            .join(artifact_id.to_string())
    }
}
