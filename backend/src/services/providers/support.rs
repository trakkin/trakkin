use std::collections::BTreeMap;

use semver::Version;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::publisher;
use crate::{
    adapters::{oci::valid_digest, provider_oci::InspectedProviderArtifact},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProvider, ProviderLaunchError, ProviderMaintainer, ProviderReleaseCompatibility,
        ProviderReleaseInspection, TrustProviderSource,
    },
};

pub(super) fn latest_release(
    available_providers: &[AvailableProvider],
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
            "The provider source is invalid.",
            "repositoryUrl",
            "invalid_provider_repository_url",
            "Enter an HTTPS repository URL. HTTP is allowed on loopback.",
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
        "The provider request is invalid.",
        "indexDigest",
        "invalid_provider_index_digest",
        "Use a lowercase SHA-256 digest for the provider index.",
    ))
}

pub(super) fn inspection_snapshot(
    inspection: InspectedProviderArtifact,
    platform: String,
) -> Result<ProviderReleaseInspection, ApplicationError> {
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
    let maintainer = metadata.maintainer.map(|maintainer| ProviderMaintainer {
        name: maintainer.name,
        email: maintainer.email,
        url: maintainer.url,
    });

    let platform_available = compatibility != ProviderReleaseCompatibility::UnsupportedPlatform;

    Ok(ProviderReleaseInspection {
        publisher: None,
        verification_error: None,
        provider_id: metadata.id,
        version: metadata.version.to_string(),
        name: metadata.name,
        icon: metadata.icon,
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

fn valid_annotation(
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

fn invalid_provider_annotation(error: impl std::fmt::Display) -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::InvalidProviderData,
        format!("The provider metadata is invalid. {error}"),
    )
}

pub(super) fn parse_provider_version(value: &str) -> Result<Version, ApplicationError> {
    let version = Version::parse(value).map_err(|error| {
        ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "The provider request is invalid.",
            "version",
            "invalid_provider_version",
            format!("Enter a valid semantic version. {error}"),
        )
    })?;
    if !version.build.is_empty() {
        return Err(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "The provider request is invalid.",
            "version",
            "invalid_provider_version",
            "The provider version must not contain build metadata.",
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
            "Provider installation isn't supported on this host.",
        ))
    }
}

pub(super) fn provider_launch_application_error(error: ProviderLaunchError) -> ApplicationError {
    match error {
        ProviderLaunchError::NotInstalled(_) => ApplicationError::new(
            ApplicationErrorCode::ProviderNotFound,
            "This provider is not installed.",
        ),
        ProviderLaunchError::InvalidInstallation { reason, .. } => {
            ApplicationError::new(ApplicationErrorCode::InvalidProviderData, reason)
        }
        error @ (ProviderLaunchError::Registry(_) | ProviderLaunchError::Storage(_)) => {
            crate::storage::providers::internal_error(error)
        }
    }
}

pub(super) fn provider_update_error_message(error: &ApplicationError) -> String {
    error.field_problems.first().map_or_else(
        || error.message.clone(),
        |problem| format!("{}: {}", error.message, problem.message),
    )
}
