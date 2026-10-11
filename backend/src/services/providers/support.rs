use std::collections::BTreeMap;

use semver::Version;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    adapters::provider_oci::InspectedProviderArtifact,
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        ProviderMaintainerSnapshot, ProviderReleaseCompatibility, ProviderReleaseInspectionSnapshot,
    },
};

pub(super) fn inspection_snapshot(
    inspection: InspectedProviderArtifact,
    platform: String,
) -> Result<ProviderReleaseInspectionSnapshot, ApplicationError> {
    let InspectedProviderArtifact {
        metadata,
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
            "providers are unsupported on this host platform",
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
