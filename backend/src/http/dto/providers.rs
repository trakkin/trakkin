use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::ApplicationError,
    http::dto::timestamp,
    models::providers::{self, ProviderReleaseInspectionSnapshot, ProviderSourceSnapshot},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider advertised by a registry. Listing a version does not verify its platform support."
)]
pub(crate) struct AvailableProviderSnapshot {
    pub provider_id: String,
    #[doc = "Semantic versions, newest first."]
    pub versions: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Whether the release offers an artifact for this host and supports its provider protocol."
)]
pub(crate) enum ProviderReleaseCompatibility {
    Compatible,
    UnsupportedPlatform,
    IncompatibleProtocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "Contact details supplied by the provider author.")]
pub(crate) struct ProviderMaintainerSnapshot {
    pub name: String,
    pub email: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Grant or revoke permission to run binaries from an existing registry.")]
pub struct ChangeProviderSourceTrustRequest {
    pub trusted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "An OCI repository to add to the instance.")]
pub struct TrustProviderSourceRequest {
    #[serde(default)]
    #[doc = "Grant permission to execute programs from this repository. Defaults to false."]
    pub trust_execution: bool,
    #[doc = "Repository URL without a tag or digest. Use HTTPS except for a loopback registry."]
    pub repository_url: String,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An OCI repository and the release list from its last check.")]
pub struct ProviderSourceResponse {
    pub id: Uuid,
    pub repository_url: String,
    pub available_providers: Vec<AvailableProviderSnapshot>,
    pub trusted_at: String,
    #[doc = "When permission to run code from this source was revoked. Null while execution is trusted."]
    pub revoked_at: Option<String>,
    pub last_checked_at: Option<String>,
    #[doc = "The last registry check error. Cached versions may still be listed."]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Metadata for one release and the result of checking it against this host.")]
pub struct ProviderReleaseInspectionResponse {
    pub provider_id: String,
    pub version: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub repository_url: Option<String>,
    pub homepage_url: Option<String>,
    pub documentation_url: Option<String>,
    pub release_notes_url: Option<String>,
    pub license: Option<String>,
    pub maintainer: Option<ProviderMaintainerSnapshot>,
    pub distributor: Option<String>,
    pub published_at: Option<String>,
    #[doc = "Source revision declared by the release."]
    pub revision: Option<String>,
    pub platforms: Vec<String>,
    pub protocol: String,
    pub compatibility: ProviderReleaseCompatibility,
    pub platform: String,
    pub index_digest: String,
    #[doc = "Digest of the manifest for the selected platform."]
    pub manifest_digest: Option<String>,
    pub metadata_digest: Option<String>,
    pub binary_digest: Option<String>,
    #[doc = "Expected executable size in bytes for this platform."]
    pub binary_size: Option<usize>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider found in the provider folder.")]
pub struct ProviderResponse {
    #[doc = "Name of the executable without its `trakkin-provider-` prefix."]
    pub provider_id: String,
}

impl From<providers::AvailableProviderSnapshot> for AvailableProviderSnapshot {
    fn from(source: providers::AvailableProviderSnapshot) -> Self {
        Self {
            provider_id: source.provider_id,
            versions: source.versions,
        }
    }
}

impl From<providers::ProviderReleaseCompatibility> for ProviderReleaseCompatibility {
    fn from(source: providers::ProviderReleaseCompatibility) -> Self {
        match source {
            providers::ProviderReleaseCompatibility::Compatible => Self::Compatible,
            providers::ProviderReleaseCompatibility::UnsupportedPlatform => {
                Self::UnsupportedPlatform
            }
            providers::ProviderReleaseCompatibility::IncompatibleProtocol => {
                Self::IncompatibleProtocol
            }
        }
    }
}

impl From<providers::ProviderMaintainerSnapshot> for ProviderMaintainerSnapshot {
    fn from(source: providers::ProviderMaintainerSnapshot) -> Self {
        Self {
            name: source.name,
            email: source.email,
            url: source.url,
        }
    }
}

impl ProviderSourceResponse {
    pub fn from_snapshot(snapshot: ProviderSourceSnapshot) -> Result<Self, ApplicationError> {
        Ok(Self {
            id: snapshot.id,
            repository_url: snapshot.repository_url,
            available_providers: snapshot
                .available_providers
                .into_iter()
                .map(Into::into)
                .collect(),
            trusted_at: timestamp(snapshot.trusted_at)?,
            revoked_at: snapshot.revoked_at.map(timestamp).transpose()?,
            last_checked_at: snapshot.last_checked_at.map(timestamp).transpose()?,
            last_error: snapshot.last_error,
        })
    }
}

impl ProviderReleaseInspectionResponse {
    pub fn from_snapshot(
        snapshot: ProviderReleaseInspectionSnapshot,
    ) -> Result<Self, ApplicationError> {
        Ok(Self {
            provider_id: snapshot.provider_id,
            version: snapshot.version,
            name: snapshot.name,
            description: snapshot.description,
            repository_url: snapshot.repository_url,
            homepage_url: snapshot.homepage_url,
            documentation_url: snapshot.documentation_url,
            release_notes_url: snapshot.release_notes_url,
            license: snapshot.license,
            maintainer: snapshot.maintainer.map(Into::into),
            distributor: snapshot.distributor,
            published_at: snapshot.published_at.map(timestamp).transpose()?,
            revision: snapshot.revision,
            platforms: snapshot.platforms,
            protocol: snapshot.protocol,
            compatibility: snapshot.compatibility.into(),
            platform: snapshot.platform,
            index_digest: snapshot.index_digest,
            manifest_digest: snapshot.manifest_digest,
            metadata_digest: snapshot.metadata_digest,
            binary_digest: snapshot.binary_digest,
            binary_size: snapshot.binary_size,
        })
    }
}
