use std::collections::{BTreeMap, BTreeSet};

use oci_client::{
    Client, Reference,
    manifest::{
        OCI_IMAGE_INDEX_MEDIA_TYPE, OCI_IMAGE_MEDIA_TYPE, OciDescriptor, OciImageIndex,
        OciImageManifest, OciManifest,
    },
    secrets::RegistryAuth,
};
use semver::Version;
use sha2::{Digest, Sha256};
use trakkin_provider_release::{
    PROVIDER_ARTIFACT_TYPE, PROVIDER_BINARY_MEDIA_TYPE, PROVIDER_METADATA_MEDIA_TYPE,
    ProviderMetadata, parse_release_tag as parse_provider_release_tag,
};
use trakkin_provider_sdk::PROTOCOL_VERSION;

use crate::{
    adapters::oci::{OciTransport, ParsedRepository, RepositoryProtocol, registry_error},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ProviderReleaseCompatibility, ProviderSourceSnapshot,
    },
};

const MAXIMUM_INDEX_BYTES: usize = 1024 * 1024;
const MAXIMUM_MANIFEST_BYTES: usize = 1024 * 1024;
const MAXIMUM_METADATA_BYTES: usize = 64 * 1024;
const MAXIMUM_BINARY_BYTES: usize = 256 * 1024 * 1024;
const MAXIMUM_TAGS: usize = 100_000;

#[derive(Clone, Default)]
pub(crate) struct OciProviderSource {
    transport: OciTransport,
}

#[derive(Clone, Debug)]
pub(crate) struct InspectedProviderArtifact {
    pub metadata: ProviderMetadata,
    pub index_annotations: BTreeMap<String, String>,
    pub index_digest: String,
    pub manifest_digest: String,
    pub metadata_digest: String,
    pub binary_digest: String,
    pub binary_size: usize,
    pub compatibility: ProviderReleaseCompatibility,
}

#[derive(Clone, Copy)]
struct ProviderArtifactRequest<'a> {
    source: &'a ProviderSourceSnapshot,
    provider_id: &'a str,
    version: &'a Version,
    platform: &'a str,
}

pub(crate) trait ArtifactMetadata {
    fn validate(
        &self,
        expected_provider_id: &str,
        expected_version: &Version,
        artifact_platform: &str,
    ) -> Result<(), ApplicationError>;
    fn compatibility(&self, platform_available: bool) -> ProviderReleaseCompatibility;
}

impl ArtifactMetadata for ProviderMetadata {
    fn validate(
        &self,
        expected_provider_id: &str,
        expected_version: &Version,
        artifact_platform: &str,
    ) -> Result<(), ApplicationError> {
        self.validate_document().map_err(invalid_provider)?;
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

impl OciProviderSource {
    pub(crate) async fn list_releases(
        &self,
        source: &ProviderSourceSnapshot,
    ) -> Result<Vec<AvailableProviderSnapshot>, ApplicationError> {
        let repository = parse_repository_url(&source.repository_url)?;
        let tags = self
            .transport
            .list_tags(&repository, MAXIMUM_TAGS)
            .await
            .map_err(provider_source_error)?;
        Ok(available_providers(tags))
    }

    pub(crate) async fn inspect(
        &self,
        source: &ProviderSourceSnapshot,
        provider_id: &str,
        version: &Version,
        platform: &str,
    ) -> Result<InspectedProviderArtifact, ApplicationError> {
        let reference = tagged_reference(source, provider_id, version)?;
        let request = ProviderArtifactRequest {
            source,
            provider_id,
            version,
            platform,
        };
        self.resolve_artifact(request, reference).await
    }

    fn client(&self, protocol: RepositoryProtocol) -> &Client {
        self.transport.client(protocol)
    }

    async fn resolve_artifact(
        &self,
        request: ProviderArtifactRequest<'_>,
        reference: Reference,
    ) -> Result<InspectedProviderArtifact, ApplicationError> {
        let repository = parse_repository_url(&request.source.repository_url)?;
        let (index_bytes, index_digest) = self
            .client(repository.protocol)
            .pull_manifest_raw(
                &reference,
                &RegistryAuth::Anonymous,
                &[OCI_IMAGE_INDEX_MEDIA_TYPE],
            )
            .await
            .map_err(registry_error)
            .map_err(provider_source_error)?;
        ensure_bounded(index_bytes.len(), MAXIMUM_INDEX_BYTES, "provider OCI index")?;
        verify_digest(&index_bytes, &index_digest, "provider OCI index")?;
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
            select_release_manifest(&index, request.platform)?;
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
        let metadata = serde_json::from_slice::<ProviderMetadata>(&metadata_bytes)
            .map_err(invalid_provider)?;
        metadata.validate(request.provider_id, request.version, &artifact_platform)?;
        let compatibility = metadata.compatibility(platform_available);

        Ok(InspectedProviderArtifact {
            metadata,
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

#[cfg(test)]
fn valid_repository_url(value: &str) -> bool {
    parse_repository_url(value).is_ok()
}

fn parse_repository_url(value: &str) -> Result<ParsedRepository, ApplicationError> {
    crate::adapters::oci::parse_repository_url(value).map_err(invalid_provider)
}

fn available_providers(tags: impl IntoIterator<Item = String>) -> Vec<AvailableProviderSnapshot> {
    let mut releases = BTreeMap::<String, BTreeSet<Version>>::new();
    for tag in tags {
        if let Some((provider_id, version)) = parse_provider_release_tag(&tag) {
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
mod tests {
    use semver::VersionReq;
    use trakkin_provider_release::{PROVIDER_SCHEMA, ProviderMaintainer, valid_provider_key};

    use super::*;
    use crate::adapters::oci::valid_digest;

    #[test]
    fn metadata_requires_identity_and_platform() {
        let metadata = ProviderMetadata {
            schema: PROVIDER_SCHEMA.to_owned(),
            id: "dev.trakkin.fixture".to_owned(),
            name: Some("Fixture".to_owned()),
            description: None,
            version: Version::new(1, 2, 3),
            platforms: vec!["linux/amd64".to_owned()],
            protocol: VersionReq::parse("1.0").unwrap(),
            repo: Some("https://github.com/trakkin/trakkin".to_owned()),
            homepage: None,
            documentation: None,
            release_notes: None,
            license: Some("Apache-2.0".to_owned()),
            maintainer: Some(ProviderMaintainer {
                name: "Trakkin".to_owned(),
                email: None,
                url: Some("https://trakkin.dev".to_owned()),
            }),
        };

        metadata
            .validate("dev.trakkin.fixture", &Version::new(1, 2, 3), "linux/amd64")
            .expect("metadata is compatible");
        assert!(
            metadata
                .validate("dev.trakkin.fixture", &Version::new(1, 2, 3), "linux/arm64",)
                .is_err()
        );
        assert_eq!(
            metadata.compatibility(true),
            ProviderReleaseCompatibility::Compatible
        );
    }

    #[test]
    fn a_release_names_the_platforms_and_protocol_versions_it_supports() {
        use ProviderReleaseCompatibility::{Compatible, IncompatibleProtocol, UnsupportedPlatform};

        let mut metadata: ProviderMetadata = serde_json::from_value(serde_json::json!({
            "schema": PROVIDER_SCHEMA,
            "id": "dev.trakkin.example",
            "version": "0.0.0",
            "platforms": ["linux/amd64"],
            "protocol": "1.0",
        }))
        .unwrap();
        assert_eq!(metadata.compatibility(false), UnsupportedPlatform);
        for (protocol, expected) in [
            ("1.0", Compatible),
            ("=1.0", Compatible),
            (">=1.0, <3.0", Compatible),
            ("1.1", IncompatibleProtocol),
            ("2.0", IncompatibleProtocol),
        ] {
            metadata.protocol = protocol.parse().unwrap();
            assert_eq!(metadata.compatibility(true), expected, "{protocol}");
        }
    }

    #[test]
    fn provider_ids_reject_empty_components() {
        assert!(valid_provider_key("dev.trakkin.fixture"));
        assert!(!valid_provider_key("dev..fixture"));
        assert!(!valid_provider_key("Dev.trakkin.fixture"));
    }

    #[test]
    fn provider_digests_require_lowercase_sha256() {
        assert!(valid_digest(&format!("sha256:{}", "a".repeat(64))));
        assert!(!valid_digest(&format!("sha256:{}", "A".repeat(64))));
        assert!(!valid_digest(&format!("sha512:{}", "a".repeat(64))));
    }

    #[test]
    fn repository_urls_include_the_registry_protocol() {
        assert!(valid_repository_url(
            "https://registry.example/trakkin/providers"
        ));
        assert!(valid_repository_url(
            "http://127.0.0.1:5000/trakkin-dev/providers"
        ));
        assert!(valid_repository_url(
            "http://localhost:5000/trakkin-dev/providers"
        ));
        assert!(!valid_repository_url(
            "http://registry.example/trakkin/providers"
        ));
        assert!(!valid_repository_url("registry.example/trakkin/providers"));
        assert!(!valid_repository_url(
            "ftp://registry.example/trakkin/providers"
        ));
        assert!(!valid_repository_url(
            "https://registry.example/trakkin/providers:latest"
        ));
    }

    proptest::proptest! {
        #[test]
        fn catalog_round_trips_without_platform_collisions(id in "[a-z]{1,122}", patch in 0u32..1000) {
            let version=Version::new(1,0,patch.into());
            let tag=provider_release_tag(&id,&version);
            assert_eq!(tag.is_ok(),id.len()+2+version.to_string().len()<=128);
            if let Ok(tag)=tag{assert_eq!(parse_provider_release_tag(&tag),Some((id.clone(),version.clone())));}
            if let Some(platform)=trakkin_provider_release::platform_tag(&id,&version,"linux/amd64"){assert!(parse_provider_release_tag(&platform).is_none());}
        }
    }

    #[test]
    fn prerelease_and_version_like_id_are_distinct() {
        let left = provider_release_tag("books.example", &Version::parse("1.0.0-v2.0.0").unwrap())
            .unwrap();
        let right = provider_release_tag("books.example-v1.0.0", &Version::new(2, 0, 0)).unwrap();
        assert_ne!(left, right);
        assert_eq!(
            parse_provider_release_tag(&left).unwrap().0,
            "books.example"
        );
        assert_eq!(
            parse_provider_release_tag(&right).unwrap().0,
            "books.example-v1.0.0"
        );
        assert!(parse_provider_release_tag("books.example-v1.0.0-v2.0.0").is_none());
    }

    #[test]
    fn release_tags_form_a_multi_provider_catalog() {
        let releases = available_providers([
            "dev.trakkin.fixture_v1.0.0".to_owned(),
            "dev.trakkin.calendar_v2.0.0-beta.1".to_owned(),
            "dev.trakkin.fixture_v1.2.0".to_owned(),
            "latest".to_owned(),
        ]);
        assert_eq!(
            releases,
            vec![
                AvailableProviderSnapshot {
                    provider_id: "dev.trakkin.calendar".to_owned(),
                    versions: vec!["2.0.0-beta.1".to_owned()],
                },
                AvailableProviderSnapshot {
                    provider_id: "dev.trakkin.fixture".to_owned(),
                    versions: vec!["1.2.0".to_owned(), "1.0.0".to_owned()],
                },
            ]
        );
    }
}
