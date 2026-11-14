use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::ApplicationError,
    http::dto::timestamp,
    models::providers::{
        self, ProviderReleaseInspectionSnapshot, ProviderSnapshot, ProviderSourceSnapshot,
    },
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`manual` requires an explicit update. `automatic` can install verified newer versions. `pinned` prevents replacement, including rollback."
)]
pub(crate) enum ProviderUpdatePolicy {
    #[default]
    Manual,
    Automatic,
    Pinned,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider advertised by a registry. Listing a version does not verify its signature or platform support."
)]
pub(crate) struct AvailableProviderSnapshot {
    #[doc = "Provider ID in the form `<source UUID>/<published ID>`."]
    pub provider_id: String,
    #[doc = "Semantic versions, newest first."]
    pub versions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(tag = "method", rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "For `keyless`, supply the OIDC issuer and one to four exact certificate identity URLs. For `publicKey`, supply a PEM-encoded public key. The choice applies to every provider in this source."
)]
pub(crate) enum ProviderPublisher {
    Keyless {
        issuer: String,
        #[schema(min_items = 1, max_items = 4)]
        identities: Vec<String>,
    },
    PublicKey {
        pem: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Whether the release offers an artifact for this host and supports its provider protocol. Signature verification is reported separately."
)]
pub(crate) enum ProviderReleaseCompatibility {
    Compatible,
    UnsupportedPlatform,
    IncompatibleProtocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(
    description = "Contact details supplied by the provider author. They do not establish who signed the release."
)]
pub(crate) struct ProviderMaintainerSnapshot {
    pub name: String,
    pub email: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A retained installation that may be available for rollback.")]
pub(crate) struct RetainedProviderInstallationSnapshot {
    #[doc = "Use this ID as `retainedArtifactId` to select this installation."]
    pub artifact_id: Uuid,
    pub version: String,
    pub index_digest: String,
    pub binary_digest: String,
    pub platform: Option<String>,
    #[doc = "Whether this installation is currently serving requests."]
    pub active: bool,
    pub verified: bool,
    pub compatible: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Grant or revoke permission to run binaries from an existing registry.")]
pub struct ChangeProviderSourceTrustRequest {
    pub trusted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Automatic release checks for one provider source. Only trusted sources outside restore quarantine are scheduled."
)]
pub struct ProviderSourceChecks {
    pub enabled: bool,
    #[schema(minimum = 1)]
    pub interval_minutes: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "An OCI repository to add to the instance.")]
pub struct TrustProviderSourceRequest {
    #[doc = "Defaults to automatic checks every six hours."]
    pub checks: Option<ProviderSourceChecks>,
    #[serde(default)]
    #[doc = "Grant permission to execute programs from this repository. Defaults to false."]
    pub trust_execution: bool,
    #[doc = "Optional signer identity for release verification."]
    pub publisher: Option<ProviderPublisher>,
    #[doc = "Repository URL without a tag or digest. Use HTTPS except for a loopback registry."]
    pub repository_url: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Selects one inspected release from a trusted repository.")]
pub struct InstallProviderRequest {
    #[doc = "The registry that supplied the release."]
    pub source_id: Uuid,
    #[doc = "Provider ID in the form `<source UUID>/<published ID>`."]
    pub provider_id: String,
    #[doc = "The version you inspected, without a leading `v`."]
    pub version: String,
    #[doc = "The `sha256:` digest of the OCI index returned by release inspection, not the binary digest."]
    pub index_digest: String,
    #[serde(default)]
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Selects a newer version or a different digest of the current version.")]
pub struct UpdateProviderRequest {
    #[doc = "Use rollback to select an older installation."]
    pub version: String,
    #[doc = "The `sha256:` digest of the OCI index returned by release inspection, not the binary digest."]
    pub index_digest: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The update policy to apply to the installed provider. Automatic updates require publisher verification."
)]
pub struct ChangeProviderUpdatePolicyRequest {
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An OCI repository and the release list from its last check.")]
pub struct ProviderSourceResponse {
    pub id: Uuid,
    pub checks: ProviderSourceChecks,
    pub repository_url: String,
    pub publisher: Option<ProviderPublisher>,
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
    #[doc = "The verified signer, if available."]
    pub publisher: Option<String>,
    #[doc = "Why verification failed. Absence of an error alone does not prove a signature was verified."]
    pub verification_error: Option<String>,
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
    #[doc = "Source revision declared by the publisher."]
    pub revision: Option<String>,
    pub platforms: Vec<String>,
    pub protocol: String,
    pub compatibility: ProviderReleaseCompatibility,
    pub platform: String,
    #[doc = "Pin this digest when installing or updating the inspected release."]
    pub index_digest: String,
    #[doc = "Digest of the manifest for the selected platform."]
    pub manifest_digest: Option<String>,
    pub metadata_digest: Option<String>,
    pub binary_digest: Option<String>,
    #[doc = "Expected executable size in bytes for this platform."]
    pub binary_size: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An available release. Inspect it to get the digest required for an update."
)]
pub struct ProviderUpdateResponse {
    pub version: String,
    pub discovered_at: String,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The provider release currently active on this instance.")]
pub struct ProviderResponse {
    pub publisher: Option<String>,
    #[doc = "Provider ID in the form `<source UUID>/<published ID>`."]
    pub provider_id: String,
    pub source_id: Uuid,
    pub name: Option<String>,
    pub description: Option<String>,
    pub version: String,
    pub platform: String,
    #[doc = "The OCI index selected at installation."]
    pub index_digest: String,
    #[doc = "SHA-256 digest of the executable."]
    pub binary_digest: String,
    pub update_policy: ProviderUpdatePolicy,
    pub available_update: Option<ProviderUpdateResponse>,
    #[doc = "Why the most recent update attempt failed."]
    pub last_update_error: Option<String>,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Current deployment and installation history for one provider.")]
pub struct ProviderHistoryResponse {
    provider_id: String,
    #[doc = "The active installation."]
    artifact_id: Uuid,
    #[doc = "Copy this value to `expectedGeneration` when requesting a rollback."]
    generation: super::scalars::Signed64,
    installations: Vec<RetainedProviderInstallationSnapshot>,
    activations: Vec<ProviderActivationResponse>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A switch from one installed artifact to another.")]
struct ProviderActivationResponse {
    #[doc = "Deployment number assigned by this activation."]
    generation: super::scalars::Signed64,
    previous_artifact_id: Option<Uuid>,
    artifact_id: Uuid,
    selection_kind: String,
    #[doc = "Operator-supplied reason for recovery, if recorded."]
    reason: Option<String>,
}

impl From<providers::ProviderUpdatePolicy> for ProviderUpdatePolicy {
    fn from(source: providers::ProviderUpdatePolicy) -> Self {
        match source {
            providers::ProviderUpdatePolicy::Manual => Self::Manual,
            providers::ProviderUpdatePolicy::Automatic => Self::Automatic,
            providers::ProviderUpdatePolicy::Pinned => Self::Pinned,
        }
    }
}

impl From<ProviderUpdatePolicy> for providers::ProviderUpdatePolicy {
    fn from(source: ProviderUpdatePolicy) -> Self {
        match source {
            ProviderUpdatePolicy::Manual => Self::Manual,
            ProviderUpdatePolicy::Automatic => Self::Automatic,
            ProviderUpdatePolicy::Pinned => Self::Pinned,
        }
    }
}

impl From<providers::AvailableProviderSnapshot> for AvailableProviderSnapshot {
    fn from(source: providers::AvailableProviderSnapshot) -> Self {
        Self {
            provider_id: source.provider_id,
            versions: source.versions,
        }
    }
}

impl From<providers::ProviderPublisher> for ProviderPublisher {
    fn from(source: providers::ProviderPublisher) -> Self {
        match source {
            providers::ProviderPublisher::Keyless { issuer, identities } => {
                Self::Keyless { issuer, identities }
            }
            providers::ProviderPublisher::PublicKey { pem } => Self::PublicKey { pem },
        }
    }
}

impl From<ProviderPublisher> for providers::ProviderPublisher {
    fn from(source: ProviderPublisher) -> Self {
        match source {
            ProviderPublisher::Keyless { issuer, identities } => {
                Self::Keyless { issuer, identities }
            }
            ProviderPublisher::PublicKey { pem } => Self::PublicKey { pem },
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

impl From<providers::RetainedProviderInstallationSnapshot>
    for RetainedProviderInstallationSnapshot
{
    fn from(source: providers::RetainedProviderInstallationSnapshot) -> Self {
        Self {
            artifact_id: source.artifact_id,
            version: source.version,
            index_digest: source.index_digest,
            binary_digest: source.binary_digest,
            platform: source.platform,
            active: source.active,
            verified: source.verified,
            compatible: source.compatible,
        }
    }
}

impl From<ProviderSourceChecks> for providers::ProviderSourceChecks {
    fn from(value: ProviderSourceChecks) -> Self {
        Self {
            enabled: value.enabled,
            interval_minutes: value.interval_minutes,
        }
    }
}

impl ProviderSourceResponse {
    pub fn from_snapshot(snapshot: ProviderSourceSnapshot) -> Result<Self, ApplicationError> {
        Ok(Self {
            id: snapshot.id,
            checks: ProviderSourceChecks {
                enabled: snapshot.checks.enabled,
                interval_minutes: snapshot.checks.interval_minutes,
            },
            repository_url: snapshot.repository_url,
            publisher: snapshot.publisher.map(Into::into),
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
            publisher: snapshot.publisher,
            verification_error: snapshot.verification_error,
        })
    }
}

impl ProviderResponse {
    pub fn from_snapshot(snapshot: ProviderSnapshot) -> Result<Self, ApplicationError> {
        Ok(Self {
            provider_id: snapshot.provider_id,
            source_id: snapshot.source_id,
            name: snapshot.name,
            description: snapshot.description,
            version: snapshot.version,
            platform: snapshot.platform,
            index_digest: snapshot.index_digest,
            binary_digest: snapshot.binary_digest,
            publisher: snapshot.publisher,
            update_policy: snapshot.update_policy.into(),
            available_update: snapshot
                .available_update
                .map(|update| {
                    Ok::<_, ApplicationError>(ProviderUpdateResponse {
                        version: update.version,
                        discovered_at: timestamp(update.discovered_at)?,
                    })
                })
                .transpose()?,
            last_update_error: snapshot.last_update_error,
            installed_at: timestamp(snapshot.installed_at)?,
            updated_at: timestamp(snapshot.updated_at)?,
        })
    }
}

impl From<crate::models::providers::ProviderHistorySnapshot> for ProviderHistoryResponse {
    fn from(snapshot: crate::models::providers::ProviderHistorySnapshot) -> Self {
        Self {
            provider_id: snapshot.provider_id,
            artifact_id: snapshot.artifact_id,
            generation: super::scalars::Signed64(snapshot.generation),
            installations: snapshot.installations.into_iter().map(Into::into).collect(),
            activations: snapshot
                .activations
                .into_iter()
                .map(|activation| ProviderActivationResponse {
                    generation: super::scalars::Signed64(activation.generation),
                    previous_artifact_id: activation.previous_artifact_id,
                    artifact_id: activation.artifact_id,
                    selection_kind: activation.selection_kind,
                    reason: activation.reason,
                })
                .collect(),
        }
    }
}
