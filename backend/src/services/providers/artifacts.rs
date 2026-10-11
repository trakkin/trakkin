#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use super::*;

impl PostgresProviderRegistry {
    pub(super) async fn prepare_artifact(
        &self,
        source: &ProviderSourceSnapshot,
        provider_id: &str,
        version: &Version,
        index_digest: &str,
        artifact_id: Uuid,
    ) -> Result<PreparedArtifact, ApplicationError> {
        ProviderIdentity::parse_for_source(provider_id, source.id).map_err(|_| {
            ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider identity does not match the approved source",
            )
        })?;
        let staging_root = self.persistent_root.join("staging");
        ensure_plain_directory(&staging_root)
            .await
            .map_err(internal_error)?;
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
                "candidate bytes do not match the approved digest",
            ));
        }
        self.validate_artifact_metadata(
            provider_id,
            &version.to_string(),
            &self.platform,
            artifact.metadata_value.clone(),
        )
        .map_err(internal_error)?;
        self.stage_artifact(artifact_id, &artifact.binary).await?;
        Ok(PreparedArtifact {
            artifact_id,
            artifact,
        })
    }

    pub(super) async fn stage_artifact(
        &self,
        artifact_id: Uuid,
        binary: &[u8],
    ) -> Result<(), ApplicationError> {
        let staging = self
            .persistent_root
            .join("staging")
            .join(artifact_id.to_string());
        let artifact = self.artifact_directory(artifact_id);
        ensure_plain_directory(&self.persistent_root.join("artifacts"))
            .await
            .map_err(internal_error)?;
        remove_path_if_present(&staging)
            .await
            .map_err(internal_error)?;
        if tokio::fs::try_exists(&artifact)
            .await
            .map_err(internal_error)?
        {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider artifact ID already exists",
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
}

pub(super) async fn artifact_matches(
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
