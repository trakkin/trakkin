use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
};

use oci_client::{
    Client, Reference,
    manifest::{
        OCI_IMAGE_INDEX_MEDIA_TYPE, OCI_IMAGE_MEDIA_TYPE, OciDescriptor, OciImageIndex,
        OciImageManifest, OciManifest,
    },
    secrets::RegistryAuth,
};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use trakkin_provider_release::{
    PROVIDER_ARTIFACT_TYPE, PROVIDER_BINARY_MEDIA_TYPE, PROVIDER_METADATA_MEDIA_TYPE,
    ProviderMetadata, parse_release_tag,
};
use trakkin_provider_sdk::PROTOCOL_VERSION;

use crate::{
    adapters::oci::{
        OciTransport, ParsedRepository, RepositoryProtocol, registry_error, valid_digest,
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ProviderIdentity, ProviderReleaseCompatibility,
        ProviderSourceSnapshot,
    },
};

const MAXIMUM_INDEX_BYTES: usize = 1024 * 1024;
const MAXIMUM_MANIFEST_BYTES: usize = 1024 * 1024;
const MAXIMUM_METADATA_BYTES: usize = 256 * 1024;
pub(crate) const MAXIMUM_BINARY_BYTES: usize = 256 * 1024 * 1024;
const MAXIMUM_TAGS: usize = 100_000;

pub(crate) type ProviderArtifactFuture<'a> =
    Pin<Box<dyn Future<Output = Result<PulledProviderArtifact, ApplicationError>> + Send + 'a>>;
pub(crate) type ProviderInspectionFuture<'a> =
    Pin<Box<dyn Future<Output = Result<InspectedProviderArtifact, ApplicationError>> + Send + 'a>>;
pub(crate) type ProviderReleasesFuture<'a> = Pin<
    Box<dyn Future<Output = Result<Vec<AvailableProviderSnapshot>, ApplicationError>> + Send + 'a>,
>;

pub(crate) type Attestations<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<Vec<u8>>, ApplicationError>> + Send + 'a>>;

pub(crate) trait ProviderArtifactSource: Send + Sync {
    fn attestations<'a>(&'a self, _url: &'a str, _digest: &'a str) -> Attestations<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_releases<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
    ) -> ProviderReleasesFuture<'a>;

    fn inspect<'a>(
        &'a self,
        _source: &'a ProviderSourceSnapshot,
        _provider_id: &'a str,
        _version: &'a Version,
        _platform: &'a str,
    ) -> ProviderInspectionFuture<'a> {
        Box::pin(async {
            Err(invalid_provider(
                "provider artifact source does not support release inspection",
            ))
        })
    }

    fn pull_pinned<'a>(
        &'a self,
        _source: &'a ProviderSourceSnapshot,
        _provider_id: &'a str,
        _version: &'a Version,
        _index_digest: &'a str,
        _platform: &'a str,
    ) -> ProviderArtifactFuture<'a> {
        Box::pin(async {
            Err(invalid_provider(
                "provider artifact source does not support digest-pinned pulls",
            ))
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct OciProviderSource {
    transport: OciTransport,
}

#[derive(Clone, Debug)]
pub(crate) struct PulledProviderArtifact {
    pub metadata: ProviderMetadata,
    pub metadata_value: Value,
    pub binary: Vec<u8>,
    pub index_digest: String,
    pub binary_digest: String,
}

#[derive(Clone, Debug)]
pub(crate) struct InspectedProviderArtifact {
    pub metadata: ProviderMetadata,
    pub metadata_value: Value,
    pub index_annotations: BTreeMap<String, String>,
    pub index_digest: String,
    pub manifest_digest: String,
    pub metadata_digest: String,
    pub binary_digest: String,
    pub binary_size: usize,
    pub compatibility: ProviderReleaseCompatibility,
}

struct ResolvedProviderArtifact {
    inspection: InspectedProviderArtifact,
    manifest_reference: Reference,
    binary_descriptor: OciDescriptor,
    protocol: RepositoryProtocol,
}

#[derive(Clone, Copy)]
struct ProviderArtifactRequest<'a> {
    source: &'a ProviderSourceSnapshot,
    provider_id: &'a str,
    version: &'a Version,
    platform: &'a str,
}

pub(crate) trait ArtifactMetadata {
    fn validate_release(
        &self,
        expected_provider_id: &str,
        expected_version: &Version,
        artifact_platform: &str,
    ) -> Result<(), ApplicationError>;
    fn compatibility(&self, platform_available: bool) -> ProviderReleaseCompatibility;
}

impl OciProviderSource {
    pub(crate) fn with_root_certificates(
        certificates: Vec<oci_client::client::Certificate>,
    ) -> Result<Self, ApplicationError> {
        Ok(Self {
            transport: OciTransport::with_root_certificates(certificates)
                .map_err(invalid_provider)?,
        })
    }
}

impl ProviderReleaseCompatibility {
    pub(crate) fn require_compatible(self) -> Result<(), ApplicationError> {
        match self {
            Self::Compatible => Ok(()),
            Self::UnsupportedPlatform => Err(ApplicationError::new(
                ApplicationErrorCode::ProviderNotFound,
                "provider release does not contain an artifact for this platform",
            )),
            Self::IncompatibleProtocol => Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                format!(
                    "provider release is incompatible with Trakkin provider protocol {PROTOCOL_VERSION}"
                ),
            )),
        }
    }
}

impl ArtifactMetadata for ProviderMetadata {
    fn validate_release(
        &self,
        expected_provider_id: &str,
        expected_version: &Version,
        artifact_platform: &str,
    ) -> Result<(), ApplicationError> {
        self.validate().map_err(invalid_provider)?;
        if self.id != expected_provider_id {
            return Err(invalid_provider(
                "provider metadata identity does not match the requested provider",
            ));
        }
        if &self.version != expected_version {
            return Err(invalid_provider(
                "provider metadata version does not match the requested release",
            ));
        }
        if !self
            .platforms
            .iter()
            .any(|candidate| candidate == artifact_platform)
        {
            return Err(invalid_provider(
                "provider metadata does not declare the selected platform",
            ));
        }
        Ok(())
    }

    fn compatibility(&self, platform_available: bool) -> ProviderReleaseCompatibility {
        if !platform_available {
            return ProviderReleaseCompatibility::UnsupportedPlatform;
        }
        if !self.protocol.matches(&PROTOCOL_VERSION) {
            return ProviderReleaseCompatibility::IncompatibleProtocol;
        }
        ProviderReleaseCompatibility::Compatible
    }
}

impl ProviderArtifactSource for OciProviderSource {
    fn attestations<'a>(&'a self, url: &'a str, digest: &'a str) -> Attestations<'a> {
        Box::pin(async move {
            let repository = parse_repository_url(url)?;
            let refs = self
                .transport
                .referrers(&repository, digest, MAXIMUM_INDEX_BYTES)
                .await
                .map_err(provider_source_error)?;
            let refs: OciImageIndex = serde_json::from_slice(&refs).map_err(invalid_provider)?;
            let mut bundles = Vec::new();
            for descriptor in refs
                .manifests
                .iter()
                .filter(|item| item.media_type == OCI_IMAGE_MEDIA_TYPE)
                .take(8)
            {
                let bytes = self
                    .transport
                    .pull_manifest(
                        &repository,
                        &descriptor.digest,
                        MAXIMUM_MANIFEST_BYTES,
                        OCI_IMAGE_MEDIA_TYPE,
                    )
                    .await
                    .map_err(provider_source_error)?;
                let manifest: OciImageManifest =
                    serde_json::from_slice(&bytes).map_err(invalid_provider)?;
                if manifest.subject.as_ref().is_none_or(|s| {
                    s.digest != digest || s.media_type != OCI_IMAGE_INDEX_MEDIA_TYPE
                }) {
                    continue;
                }
                let [layer] = manifest.layers.as_slice() else {
                    continue;
                };
                if !layer
                    .media_type
                    .starts_with("application/vnd.dev.sigstore.bundle.")
                    || layer.urls.is_some()
                    || !valid_digest(&layer.digest)
                {
                    continue;
                }
                let reference = format!("{}@{}", repository.reference, descriptor.digest)
                    .parse()
                    .map_err(invalid_provider)?;
                let bytes = OciTransport::pull_blob(
                    self.client(repository.protocol),
                    &reference,
                    layer,
                    1024 * 1024,
                )
                .await
                .map_err(provider_source_error)?;
                bundles.push(bytes);
            }
            Ok(bundles)
        })
    }

    fn list_releases<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
    ) -> ProviderReleasesFuture<'a> {
        Box::pin(async move {
            let repository = parse_repository_url(&source.repository_url)?;
            let tags = self
                .transport
                .list_tags(&repository, MAXIMUM_TAGS)
                .await
                .map_err(provider_source_error)?;
            Ok(available_providers(tags)
                .into_iter()
                .map(|mut provider| {
                    provider.provider_id = ProviderIdentity {
                        source_id: source.id,
                        published_id: provider.provider_id,
                    }
                    .qualified();
                    provider
                })
                .collect())
        })
    }

    fn inspect<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
        provider_id: &'a str,
        version: &'a Version,
        platform: &'a str,
    ) -> ProviderInspectionFuture<'a> {
        Box::pin(async move {
            let identity = ProviderIdentity::parse_for_source(provider_id, source.id)
                .map_err(invalid_provider)?;
            let provider_id = identity.published_id.as_str();
            let reference = tagged_reference(source, provider_id, version)?;
            let request = ProviderArtifactRequest {
                source,
                provider_id,
                version,
                platform,
            };
            Ok(self
                .resolve_artifact(request, reference, None, true)
                .await?
                .inspection)
        })
    }

    fn pull_pinned<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
        provider_id: &'a str,
        version: &'a Version,
        index_digest: &'a str,
        platform: &'a str,
    ) -> ProviderArtifactFuture<'a> {
        Box::pin(async move {
            let identity = ProviderIdentity::parse_for_source(provider_id, source.id)
                .map_err(invalid_provider)?;
            let provider_id = identity.published_id.as_str();
            if !valid_digest(index_digest) {
                return Err(invalid_provider("provider index digest is invalid"));
            }
            let repository = parse_repository_url(&source.repository_url)?;
            let reference = format!("{}@{index_digest}", repository.reference)
                .parse::<Reference>()
                .map_err(invalid_provider)?;
            let request = ProviderArtifactRequest {
                source,
                provider_id,
                version,
                platform,
            };
            self.pull_artifact(request, reference, Some(index_digest), false)
                .await
        })
    }
}

impl OciProviderSource {
    fn client(&self, protocol: RepositoryProtocol) -> &Client {
        self.transport.client(protocol)
    }

    async fn pull_artifact(
        &self,
        request: ProviderArtifactRequest<'_>,
        reference: Reference,
        expected_index_digest: Option<&str>,
        allow_incompatible: bool,
    ) -> Result<PulledProviderArtifact, ApplicationError> {
        let resolved = self
            .resolve_artifact(
                request,
                reference,
                expected_index_digest,
                allow_incompatible,
            )
            .await?;
        let binary = self
            .pull_blob(
                self.client(resolved.protocol),
                &resolved.manifest_reference,
                &resolved.binary_descriptor,
                MAXIMUM_BINARY_BYTES,
                "provider binary",
            )
            .await?;
        let inspection = resolved.inspection;
        crate::adapters::archive::validate_native_executable(&binary, request.platform)?;

        Ok(PulledProviderArtifact {
            metadata: inspection.metadata,
            metadata_value: inspection.metadata_value,
            binary,
            index_digest: inspection.index_digest,
            binary_digest: inspection.binary_digest,
        })
    }

    async fn resolve_artifact(
        &self,
        request: ProviderArtifactRequest<'_>,
        reference: Reference,
        expected_index_digest: Option<&str>,
        allow_incompatible: bool,
    ) -> Result<ResolvedProviderArtifact, ApplicationError> {
        let repository = parse_repository_url(&request.source.repository_url)?;
        let (index_bytes, index_digest) = if let Some(expected) = expected_index_digest {
            (
                self.transport
                    .pull_manifest(
                        &repository,
                        expected,
                        MAXIMUM_INDEX_BYTES,
                        OCI_IMAGE_INDEX_MEDIA_TYPE,
                    )
                    .await
                    .map_err(provider_source_error)?,
                expected.to_owned(),
            )
        } else {
            let (bytes, digest) = self
                .client(repository.protocol)
                .pull_manifest_raw(
                    &reference,
                    &RegistryAuth::Anonymous,
                    &[OCI_IMAGE_INDEX_MEDIA_TYPE],
                )
                .await
                .map_err(registry_error)
                .map_err(provider_source_error)?;
            (bytes.to_vec(), digest)
        };
        ensure_bounded(index_bytes.len(), MAXIMUM_INDEX_BYTES, "provider OCI index")?;
        verify_digest(&index_bytes, &index_digest, "provider OCI index")?;
        if expected_index_digest.is_some_and(|expected| expected != index_digest) {
            return Err(invalid_provider(
                "provider OCI index does not match the requested digest",
            ));
        }
        let index =
            match serde_json::from_slice::<OciManifest>(&index_bytes).map_err(invalid_provider)? {
                OciManifest::ImageIndex(index) => index,
                OciManifest::Image(_) => {
                    return Err(invalid_provider("provider release tag is not an OCI index"));
                }
            };
        validate_index(&index)?;
        let index_annotations = index.annotations.clone().unwrap_or_default();
        let (descriptor, platform_available, artifact_platform) =
            select_release_manifest(&index, request.platform, allow_incompatible)?;
        let manifest_reference = reference.clone_with_digest(descriptor.digest.clone());
        let manifest_bytes = self
            .transport
            .pull_manifest(
                &repository,
                &descriptor.digest,
                MAXIMUM_MANIFEST_BYTES,
                OCI_IMAGE_MEDIA_TYPE,
            )
            .await
            .map_err(provider_source_error)?;
        let manifest_digest = descriptor.digest.clone();
        ensure_bounded(
            manifest_bytes.len(),
            MAXIMUM_MANIFEST_BYTES,
            "provider OCI manifest",
        )?;
        verify_descriptor_bytes(
            &manifest_bytes,
            &descriptor.digest,
            descriptor.size,
            "provider OCI manifest",
        )?;
        if manifest_digest != descriptor.digest {
            return Err(invalid_provider(
                "provider OCI manifest digest does not match its index descriptor",
            ));
        }
        let manifest = match serde_json::from_slice::<OciManifest>(&manifest_bytes)
            .map_err(invalid_provider)?
        {
            OciManifest::Image(manifest) => manifest,
            OciManifest::ImageIndex(_) => {
                return Err(invalid_provider(
                    "provider platform descriptor points to another OCI index",
                ));
            }
        };
        let (metadata_descriptor, binary_descriptor) = validate_manifest(&manifest)?;
        let metadata_bytes = self
            .pull_blob(
                self.client(repository.protocol),
                &manifest_reference,
                metadata_descriptor,
                MAXIMUM_METADATA_BYTES,
                "provider metadata",
            )
            .await?;
        let metadata_value =
            serde_json::from_slice::<Value>(&metadata_bytes).map_err(invalid_provider)?;
        let metadata = serde_json::from_value::<ProviderMetadata>(metadata_value.clone())
            .map_err(invalid_provider)?;
        metadata.validate_release(request.provider_id, request.version, &artifact_platform)?;
        let compatibility = metadata.compatibility(platform_available);
        if !allow_incompatible {
            compatibility.require_compatible()?;
        }

        Ok(ResolvedProviderArtifact {
            inspection: InspectedProviderArtifact {
                metadata,
                metadata_value,
                index_annotations,
                index_digest,
                manifest_digest,
                metadata_digest: metadata_descriptor.digest.clone(),
                binary_digest: binary_descriptor.digest.clone(),
                binary_size: descriptor_size(
                    binary_descriptor.size,
                    MAXIMUM_BINARY_BYTES,
                    "provider binary",
                )?,
                compatibility,
            },
            manifest_reference,
            binary_descriptor: binary_descriptor.clone(),
            protocol: repository.protocol,
        })
    }

    async fn pull_blob(
        &self,
        client: &Client,
        reference: &Reference,
        descriptor: &OciDescriptor,
        maximum_bytes: usize,
        label: &'static str,
    ) -> Result<Vec<u8>, ApplicationError> {
        descriptor_size(descriptor.size, maximum_bytes, label)?;
        let bytes = crate::adapters::oci::OciTransport::pull_blob(
            client,
            reference,
            descriptor,
            maximum_bytes,
        )
        .await
        .map_err(provider_source_error)?;
        verify_descriptor_bytes(&bytes, &descriptor.digest, descriptor.size, label)?;
        Ok(bytes)
    }
}

fn validate_index(index: &OciImageIndex) -> Result<(), ApplicationError> {
    if index.schema_version != 2
        || index.media_type.as_deref() != Some(OCI_IMAGE_INDEX_MEDIA_TYPE)
        || index.artifact_type.as_deref() != Some(PROVIDER_ARTIFACT_TYPE)
        || index.manifests.is_empty()
    {
        return Err(invalid_provider("provider OCI index has an invalid shape"));
    }
    Ok(())
}

fn select_release_manifest<'a>(
    index: &'a OciImageIndex,
    platform: &str,
    allow_fallback: bool,
) -> Result<(&'a oci_client::manifest::ImageIndexEntry, bool, String), ApplicationError> {
    let Some((os, architecture)) = platform.split_once('/') else {
        return Err(invalid_provider("host OCI platform is invalid"));
    };
    let matches = index
        .manifests
        .iter()
        .filter(|descriptor| {
            descriptor.media_type == OCI_IMAGE_MEDIA_TYPE
                && descriptor.platform.as_ref().is_some_and(|candidate| {
                    candidate.os.to_string() == os
                        && candidate.architecture.to_string() == architecture
                        && candidate.variant.is_none()
                })
        })
        .collect::<Vec<_>>();
    if matches.len() > 1 {
        return Err(invalid_provider(
            "provider release contains multiple artifacts for this platform",
        ));
    }
    if let [descriptor] = matches.as_slice() {
        descriptor_size(
            descriptor.size,
            MAXIMUM_MANIFEST_BYTES,
            "provider OCI manifest",
        )?;
        return Ok((descriptor, true, platform.to_owned()));
    }
    if !allow_fallback {
        return Err(ApplicationError::new(
            ApplicationErrorCode::ProviderNotFound,
            "provider release does not contain an artifact for this platform",
        ));
    }
    let descriptor = index
        .manifests
        .iter()
        .find(|descriptor| {
            descriptor.media_type == OCI_IMAGE_MEDIA_TYPE
                && descriptor.platform.as_ref().is_some_and(|candidate| {
                    candidate.variant.is_none()
                        && matches!(candidate.os.to_string().as_str(), "linux")
                        && matches!(
                            candidate.architecture.to_string().as_str(),
                            "amd64" | "arm64"
                        )
                })
        })
        .ok_or_else(|| {
            invalid_provider("provider release contains no supported platform artifacts")
        })?;
    descriptor_size(
        descriptor.size,
        MAXIMUM_MANIFEST_BYTES,
        "provider OCI manifest",
    )?;
    let descriptor_platform = descriptor
        .platform
        .as_ref()
        .map(|candidate| format!("{}/{}", candidate.os, candidate.architecture))
        .ok_or_else(|| invalid_provider("provider platform descriptor is incomplete"))?;
    Ok((descriptor, false, descriptor_platform))
}

fn validate_manifest(
    manifest: &OciImageManifest,
) -> Result<(&OciDescriptor, &OciDescriptor), ApplicationError> {
    if manifest.schema_version != 2
        || manifest.media_type.as_deref() != Some(OCI_IMAGE_MEDIA_TYPE)
        || manifest.artifact_type.as_deref() != Some(PROVIDER_ARTIFACT_TYPE)
        || manifest.subject.is_some()
        || manifest.layers.len() != 2
    {
        return Err(invalid_provider(
            "provider platform OCI manifest has an invalid shape",
        ));
    }
    let metadata = manifest
        .layers
        .iter()
        .filter(|layer| layer.media_type == PROVIDER_METADATA_MEDIA_TYPE)
        .collect::<Vec<_>>();
    let binary = manifest
        .layers
        .iter()
        .filter(|layer| layer.media_type == PROVIDER_BINARY_MEDIA_TYPE)
        .collect::<Vec<_>>();
    let ([metadata], [binary]) = (metadata.as_slice(), binary.as_slice()) else {
        return Err(invalid_provider(
            "provider platform OCI manifest must contain one metadata and one binary layer",
        ));
    };
    descriptor_size(metadata.size, MAXIMUM_METADATA_BYTES, "provider metadata")?;
    descriptor_size(binary.size, MAXIMUM_BINARY_BYTES, "provider binary")?;
    Ok((metadata, binary))
}

fn descriptor_size(
    size: i64,
    maximum: usize,
    label: &'static str,
) -> Result<usize, ApplicationError> {
    let size = usize::try_from(size)
        .ok()
        .filter(|size| *size > 0 && *size <= maximum)
        .ok_or_else(|| invalid_provider(format!("{label} size is outside the supported limit")))?;
    Ok(size)
}

fn ensure_bounded(
    size: usize,
    maximum: usize,
    label: &'static str,
) -> Result<(), ApplicationError> {
    if size == 0 || size > maximum {
        return Err(invalid_provider(format!(
            "{label} size is outside the supported limit"
        )));
    }
    Ok(())
}

fn verify_descriptor_bytes(
    bytes: &[u8],
    digest: &str,
    size: i64,
    label: &'static str,
) -> Result<(), ApplicationError> {
    if usize::try_from(size).ok() != Some(bytes.len()) {
        return Err(invalid_provider(format!(
            "{label} size does not match its OCI descriptor"
        )));
    }
    verify_digest(bytes, digest, label)
}

fn verify_digest(bytes: &[u8], digest: &str, label: &'static str) -> Result<(), ApplicationError> {
    let expected = digest
        .strip_prefix("sha256:")
        .filter(|value| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
        .ok_or_else(|| invalid_provider(format!("{label} uses an unsupported digest")))?;
    if hex::encode(Sha256::digest(bytes)) != expected {
        return Err(invalid_provider(format!(
            "{label} does not match its OCI digest"
        )));
    }
    Ok(())
}

fn parse_repository_url(value: &str) -> Result<ParsedRepository, ApplicationError> {
    crate::adapters::oci::parse_repository_url(value).map_err(invalid_provider)
}

fn available_providers(tags: impl IntoIterator<Item = String>) -> Vec<AvailableProviderSnapshot> {
    let mut releases = BTreeMap::<String, BTreeSet<Version>>::new();
    for tag in tags {
        if let Some((provider_id, version)) = parse_release_tag(&tag) {
            releases.entry(provider_id).or_default().insert(version);
        }
    }
    releases
        .into_iter()
        .map(|(provider_id, versions)| AvailableProviderSnapshot {
            provider_id,
            versions: versions
                .into_iter()
                .rev()
                .map(|version| version.to_string())
                .collect(),
        })
        .collect()
}

fn provider_release_tag(provider_id: &str, version: &Version) -> Result<String, ApplicationError> {
    trakkin_provider_release::release_tag(provider_id, version)
        .ok_or_else(|| invalid_provider("invalid or oversized provider release tag"))
}

fn tagged_reference(
    source: &ProviderSourceSnapshot,
    provider_id: &str,
    version: &Version,
) -> Result<Reference, ApplicationError> {
    let repository = parse_repository_url(&source.repository_url)?;
    let tag = provider_release_tag(provider_id, version)?;
    format!("{}:{tag}", repository.reference)
        .parse::<Reference>()
        .map_err(invalid_provider)
}

fn provider_source_error(message: String) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, message)
}

fn invalid_provider(error: impl std::fmt::Display) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidProviderData, error.to_string())
}

#[cfg(test)]
mod tests;
