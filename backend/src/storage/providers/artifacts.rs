#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use std::path::Path;

use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::{PROVIDER_EXECUTABLE, PreparedArtifact, ProviderStore, internal_error};
use crate::{
    adapters::{oci::valid_digest, provider_oci::PulledProviderArtifact},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{ChangeProviderRelease, ProviderIdentity, ProviderSource},
};

#[derive(FromRow)]
struct PreviousArtifactRow {
    artifact_id: Uuid,
    platform: String,
    index_digest: String,
    binary_digest: String,
    metadata: Value,
    publisher: Option<String>,
}

impl ProviderStore {
    pub(crate) async fn pull_artifact(
        &self,
        source: &ProviderSource,
        provider_id: &str,
        version: &Version,
        index_digest: &str,
    ) -> Result<PulledProviderArtifact, ApplicationError> {
        ProviderIdentity::parse_for_source(provider_id, source.id).map_err(|_| {
            ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "The provider ID doesn't match the approved source.",
            )
        })?;
        let artifact = self
            .artifact_source
            .pull_pinned(source, provider_id, version, index_digest, &self.platform)
            .await?;
        if artifact.index_digest != index_digest
            || format!("sha256:{}", hex::encode(Sha256::digest(&artifact.binary)))
                != artifact.binary_digest
        {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "The downloaded provider doesn't match the approved digest.",
            ));
        }
        self.validate_artifact_metadata(
            provider_id,
            &version.to_string(),
            artifact.metadata_value.clone(),
        )
        .map_err(internal_error)?;
        Ok(artifact)
    }

    /// Stages the previous release from disk, so going back to it works without its registry.
    pub(crate) async fn prepare_previous(
        &self,
        command: &ChangeProviderRelease,
        previous_artifact_id: Option<Uuid>,
    ) -> Result<Option<PreparedArtifact>, ApplicationError> {
        let Some(previous) = sqlx::query_as::<_, PreviousArtifactRow>(
            r#"
SELECT
    artifact_id, platform, index_digest, binary_digest, metadata, publisher
FROM provider_installations
WHERE artifact_id = $1 AND version = $2 AND index_digest = $3
"#,
        )
        .bind(previous_artifact_id)
        .bind(&command.version)
        .bind(&command.index_digest)
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        if self
            .validate_artifact_metadata(
                &command.provider_id,
                &command.version,
                previous.metadata.clone(),
            )
            .is_err()
            || !self
                .artifact_usable(
                    previous.artifact_id,
                    &previous.platform,
                    &previous.binary_digest,
                )
                .await
                .map_err(internal_error)?
        {
            return Ok(None);
        }
        let binary = tokio::fs::read(
            self.artifact_directory(previous.artifact_id)
                .join(PROVIDER_EXECUTABLE),
        )
        .await
        .map_err(internal_error)?;
        self.stage_artifact(command.artifact_id, &binary).await?;
        Ok(Some(PreparedArtifact {
            artifact_id: command.artifact_id,
            artifact: PulledProviderArtifact {
                metadata: serde_json::from_value(previous.metadata.clone())
                    .map_err(internal_error)?,
                metadata_value: previous.metadata,
                binary,
                index_digest: previous.index_digest,
                binary_digest: previous.binary_digest,
            },
            publisher: previous.publisher,
        }))
    }

    pub(crate) async fn stage_artifact(
        &self,
        artifact_id: Uuid,
        binary: &[u8],
    ) -> Result<(), ApplicationError> {
        let staging = self
            .persistent_root
            .join("staging")
            .join(artifact_id.to_string());
        let artifact = self.artifact_directory(artifact_id);
        for name in ["staging", "artifacts"] {
            ensure_plain_directory(&self.persistent_root.join(name))
                .await
                .map_err(internal_error)?;
        }
        remove_path_if_present(&staging)
            .await
            .map_err(internal_error)?;
        if tokio::fs::try_exists(&artifact)
            .await
            .map_err(internal_error)?
        {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "A release with this artifact ID already exists.",
            ));
        }
        tokio::fs::create_dir(&staging)
            .await
            .map_err(internal_error)?;
        let executable = staging.join(PROVIDER_EXECUTABLE);
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&executable)
            .await
            .map_err(internal_error)?;
        file.write_all(binary).await.map_err(internal_error)?;
        file.sync_all().await.map_err(internal_error)?;
        drop(file);
        set_executable_permissions(&executable)
            .await
            .map_err(internal_error)?;
        tokio::fs::rename(&staging, &artifact)
            .await
            .map_err(internal_error)?;
        Ok(())
    }

    pub(crate) async fn artifact_usable(
        &self,
        artifact_id: Uuid,
        platform: &str,
        binary_digest: &str,
    ) -> Result<bool, std::io::Error> {
        Ok(platform == self.platform
            && artifact_matches(&self.artifact_directory(artifact_id), binary_digest).await?)
    }

    pub(crate) async fn remove_artifact(&self, artifact_id: Uuid) {
        for path in [
            self.artifact_directory(artifact_id),
            self.runtime_root.join(artifact_id.to_string()),
        ] {
            if let Err(error) = remove_path_if_present(&path).await {
                tracing::warn!(%artifact_id, kind = ?error.kind(), "unable to remove provider files");
            }
        }
    }
}

pub(crate) async fn artifact_matches(
    directory: &Path,
    digest: &str,
) -> Result<bool, std::io::Error> {
    let root_metadata = match tokio::fs::symlink_metadata(directory).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if !root_metadata.file_type().is_dir() || root_metadata.file_type().is_symlink() {
        return Ok(false);
    }
    let mut entries = tokio::fs::read_dir(directory).await?;
    let Some(entry) = entries.next_entry().await? else {
        return Ok(false);
    };
    if entry.file_name() != PROVIDER_EXECUTABLE || entries.next_entry().await?.is_some() {
        return Ok(false);
    }
    let metadata = tokio::fs::symlink_metadata(entry.path()).await?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        if metadata.permissions().mode() & 0o777 != 0o500 {
            return Ok(false);
        }
    }
    if !valid_digest(digest) {
        return Ok(false);
    }
    let expected = &digest["sha256:".len()..];
    let mut file = tokio::fs::File::open(entry.path()).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex::encode(hasher.finalize()) == expected)
}

pub(super) async fn ensure_plain_directory(directory: &Path) -> Result<(), std::io::Error> {
    match tokio::fs::symlink_metadata(directory).await {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            Ok(())
        }
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not a plain directory", directory.display()),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::create_dir_all(directory).await
        }
        Err(error) => Err(error),
    }
}

pub(super) async fn reset_directory(directory: &Path) -> Result<(), std::io::Error> {
    match tokio::fs::symlink_metadata(directory).await {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            tokio::fs::remove_dir_all(directory).await?;
        }
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} is not a plain directory", directory.display()),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    tokio::fs::create_dir_all(directory).await
}

pub(super) async fn remove_path_if_present(path: &Path) -> Result<(), std::io::Error> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            tokio::fs::remove_dir_all(path).await
        }
        Ok(_) => tokio::fs::remove_file(path).await,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
pub(super) async fn set_executable_permissions(path: &Path) -> Result<(), std::io::Error> {
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o500)).await
}

#[cfg(not(unix))]
pub(super) async fn set_executable_permissions(_path: &Path) -> Result<(), std::io::Error> {
    Ok(())
}
