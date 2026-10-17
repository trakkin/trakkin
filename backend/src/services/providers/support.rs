use super::*;

pub(super) fn latest_release(
    available_providers: &[AvailableProviderSnapshot],
    provider_id: &str,
    installed: &Version,
) -> Option<Version> {
    available_providers
        .iter()
        .find(|provider| provider.provider_id == provider_id)?
        .versions
        .iter()
        .filter_map(|value| Version::parse(value).ok())
        .filter(|candidate| candidate.build.is_empty() && candidate >= installed)
        .filter(|candidate| !installed.pre.is_empty() || candidate.pre.is_empty())
        .max()
}

pub(super) fn validate_source(command: &TrustProviderSource) -> Result<(), ApplicationError> {
    if command.source_id.is_nil()
        || crate::adapters::oci::parse_repository_url(&command.repository_url).is_err()
    {
        return Err(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "provider source is invalid",
            "repositoryUrl",
            "invalid_provider_repository_url",
            "an OCI repository URL is required (HTTPS, or HTTP on loopback)",
        ));
    }
    if let Some(publisher) = &command.publisher {
        publisher::validate(publisher)?;
    }
    Ok(())
}

pub(super) fn validate_index_digest(value: &str) -> Result<(), ApplicationError> {
    if valid_digest(value) {
        return Ok(());
    }
    Err(ApplicationError::field(
        ApplicationErrorCode::InvalidField,
        "provider request is invalid",
        "indexDigest",
        "invalid_provider_index_digest",
        "provider index digest must be a lowercase SHA-256 digest",
    ))
}

pub(super) fn validate_update_selection(
    current_version: &Version,
    current_index_digest: &str,
    requested_version: &Version,
    requested_index_digest: &str,
) -> Result<(), ApplicationError> {
    if requested_version < current_version {
        return Err(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "provider update request is invalid",
            "version",
            "provider_version_not_newer",
            "provider update version must not be older than the installed version",
        ));
    }
    if requested_version == current_version && requested_index_digest == current_index_digest {
        return Err(ApplicationError::field(
            ApplicationErrorCode::ProviderConflict,
            "provider release is already installed",
            "indexDigest",
            "provider_digest_already_installed",
            "select a release with a different index digest",
        ));
    }
    Ok(())
}

pub(super) fn inspection_snapshot(
    inspection: InspectedProviderArtifact,
    platform: String,
) -> Result<ProviderReleaseInspectionSnapshot, ApplicationError> {
    let InspectedProviderArtifact {
        metadata,
        metadata_value: _,
        index_annotations,
        index_digest,
        manifest_digest,
        metadata_digest,
        binary_digest,
        binary_size,
        compatibility,
    } = inspection;
    let published_at = index_annotations
        .get("org.opencontainers.image.created")
        .map(|value| OffsetDateTime::parse(value, &Rfc3339).map_err(invalid_provider_annotation))
        .transpose()?;
    let distributor = valid_annotation(&index_annotations, "org.opencontainers.image.vendor")?;
    let revision = valid_annotation(&index_annotations, "org.opencontainers.image.revision")?;
    let maintainer = metadata
        .maintainer
        .map(|maintainer| ProviderMaintainerSnapshot {
            name: maintainer.name,
            email: maintainer.email,
            url: maintainer.url,
        });

    let platform_available = compatibility != ProviderReleaseCompatibility::UnsupportedPlatform;

    Ok(ProviderReleaseInspectionSnapshot {
        publisher: None,
        verification_error: None,
        provider_id: metadata.id,
        version: metadata.version.to_string(),
        name: metadata.name,
        description: metadata.description,
        repository_url: metadata.repo,
        homepage_url: metadata.homepage,
        documentation_url: metadata.documentation,
        release_notes_url: metadata.release_notes,
        license: metadata.license,
        maintainer,
        distributor,
        published_at,
        revision,
        platforms: metadata.platforms,
        protocol: metadata.protocol.to_string(),
        compatibility,
        platform,
        index_digest,
        manifest_digest: platform_available.then_some(manifest_digest),
        metadata_digest: platform_available.then_some(metadata_digest),
        binary_digest: platform_available.then_some(binary_digest),
        binary_size: platform_available.then_some(binary_size),
    })
}

pub(super) fn valid_annotation(
    annotations: &BTreeMap<String, String>,
    key: &str,
) -> Result<Option<String>, ApplicationError> {
    let Some(value) = annotations.get(key) else {
        return Ok(None);
    };
    if value.is_empty() || value.len() > 2048 || value.contains(['\r', '\n']) {
        return Err(invalid_provider_annotation("annotation value is invalid"));
    }
    Ok(Some(value.clone()))
}

pub(super) fn invalid_provider_annotation(error: impl std::fmt::Display) -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::InvalidProviderData,
        format!("provider OCI annotations are invalid: {error}"),
    )
}

pub(super) fn parse_provider_version(value: &str) -> Result<Version, ApplicationError> {
    let version = Version::parse(value).map_err(|error| {
        ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "provider request is invalid",
            "version",
            "invalid_provider_version",
            format!("provider version must be valid SemVer: {error}"),
        )
    })?;
    if !version.build.is_empty() {
        return Err(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "provider request is invalid",
            "version",
            "invalid_provider_version",
            "provider version must not contain build metadata",
        ));
    }
    Ok(version)
}

pub(super) fn ensure_supported_platform(platform: &str) -> Result<(), ApplicationError> {
    if matches!(platform, "linux/amd64" | "linux/arm64") {
        Ok(())
    } else {
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "provider installation is unsupported on this host platform",
        ))
    }
}

pub(super) fn host_platform() -> String {
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}/{architecture}", std::env::consts::OS)
}

pub(super) fn has_database_code(error: &sqlx::Error, code: &str) -> bool {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .is_some_and(|candidate| candidate == code)
}

pub(super) fn provider_source_not_found() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderNotFound,
        "provider source was not found",
    )
}

pub(super) fn provider_not_found() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderNotFound,
        "provider is not installed",
    )
}

pub(super) fn provider_launch_application_error(error: ProviderLaunchError) -> ApplicationError {
    let code = match error {
        ProviderLaunchError::NotInstalled(_) => ApplicationErrorCode::ProviderNotFound,
        ProviderLaunchError::InvalidInstallation { .. } => {
            ApplicationErrorCode::InvalidProviderData
        }
        ProviderLaunchError::Registry(_) | ProviderLaunchError::Storage(_) => {
            ApplicationErrorCode::Internal
        }
    };
    ApplicationError::new(code, error.to_string())
}

pub(super) fn provider_update_error_message(error: &ApplicationError) -> String {
    error.field_problems.first().map_or_else(
        || error.message.clone(),
        |problem| format!("{}: {}", error.message, problem.message),
    )
}

pub(super) fn invalid_artifact(
    provider_id: &str,
    reason: impl Into<String>,
) -> ProviderLaunchError {
    ProviderLaunchError::InvalidInstallation {
        provider_id: provider_id.to_owned(),
        reason: reason.into(),
    }
}

#[track_caller]
pub(super) fn internal_error<E: std::fmt::Display>(_error: E) -> ApplicationError {
    tracing::error!(error.kind = std::any::type_name::<E>(), location = %std::panic::Location::caller(), "provider registry operation failed");
    ApplicationError::internal("provider registry failed")
}
