use serde::{Deserialize, Serialize};
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::dto::{images::provider_icon, timestamp},
    models::providers,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`manual` requires an explicit update. `automatic` can install verified newer versions. `pinned` prevents any release change."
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
pub(crate) struct AvailableProvider {
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    /// Semantic versions, newest first.
    pub versions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
#[schema(
    description = "For `keyless`, supply the OIDC issuer and one to four exact certificate identity URLs. For `public_key`, supply a PEM-encoded public key. The choice applies to every provider in this source."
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
#[serde(rename_all = "snake_case")]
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
pub(crate) struct ProviderMaintainer {
    pub name: String,
    pub email: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Grant or revoke permission to run binaries from an existing registry.")]
pub struct UpdateProviderSourceTrustRequest {
    pub trusted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Automatic release checks for one provider source. Only trusted sources outside restore quarantine are scheduled."
)]
pub struct ProviderSourceChecks {
    /// Use `null` to check only on request.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(minimum = 1, maximum = 10080, required = true)]
    pub interval_minutes: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "An OCI repository to add to the instance.")]
pub struct CreateProviderSourceRequest {
    /// Defaults to six hours. Use `null` to check only on request.
    #[serde(default = "default_interval_minutes")]
    #[schema(minimum = 1, maximum = 10080, default = 360)]
    pub interval_minutes: Option<i32>,
    #[serde(default)]
    /// Grant permission to execute programs from this repository. Defaults to false.
    pub trust_execution: bool,
    /// Optional signer identity for release verification.
    pub publisher: Option<ProviderPublisher>,
    /// Repository URL without a tag or digest. Use HTTPS except for a loopback registry.
    pub repository_url: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Selects one inspected release from a trusted repository.")]
pub struct InstallProviderRequest {
    /// The registry that supplied the release.
    pub source_id: Uuid,
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    /// The version you inspected, without a leading `v`.
    pub version: String,
    /// The `sha256:` digest of the OCI index returned by release inspection, not the binary digest.
    pub index_digest: String,
    #[serde(default)]
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Selects the published release to switch to, newer or older.")]
pub struct UpdateProviderReleaseRequest {
    /// The version you inspected, without a leading `v`.
    pub version: String,
    /// The `sha256:` digest of the OCI index returned by release inspection, not the binary digest.
    pub index_digest: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The update policy to apply to the installed provider. Automatic updates require publisher verification."
)]
pub struct UpdateProviderPolicyRequest {
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An OCI repository and the release list from its last check.")]
pub struct ProviderSource {
    pub id: Uuid,
    /// `null` for a source that is only checked on request.
    pub interval_minutes: Option<i32>,
    pub repository_url: String,
    pub publisher: Option<ProviderPublisher>,
    pub available_providers: Vec<AvailableProvider>,
    pub trusted_at: i64,
    /// When permission to run code from this source was revoked. Null while execution is trusted.
    pub revoked_at: Option<i64>,
    pub last_checked_at: Option<i64>,
    /// Untrusted and quarantined sources have no scheduled check.
    pub next_check_at: Option<i64>,
    /// The last registry check error. Cached versions may still be listed.
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Metadata for one release and the result of checking it against this host.")]
pub struct ProviderReleaseInspection {
    /// The verified signer, if available.
    pub publisher: Option<String>,
    /// Why verification failed. Absence of an error alone does not prove a signature was verified.
    pub verification_error: Option<String>,
    pub provider_id: String,
    pub version: String,
    pub name: Option<String>,
    /// Data URL of the picture embedded in the release.
    #[schema(required = true)]
    pub icon: Option<String>,
    pub description: Option<String>,
    pub repository_url: Option<String>,
    pub homepage_url: Option<String>,
    pub documentation_url: Option<String>,
    pub release_notes_url: Option<String>,
    pub license: Option<String>,
    pub maintainer: Option<ProviderMaintainer>,
    pub distributor: Option<String>,
    pub published_at: Option<i64>,
    /// Source revision declared by the publisher.
    pub revision: Option<String>,
    pub platforms: Vec<String>,
    pub protocol: String,
    pub compatibility: ProviderReleaseCompatibility,
    pub platform: String,
    /// Pass this digest when installing or switching to the inspected release.
    pub index_digest: String,
    /// Digest of the manifest for the selected platform.
    pub manifest_digest: Option<String>,
    pub metadata_digest: Option<String>,
    pub binary_digest: Option<String>,
    /// Expected executable size in bytes for this platform.
    pub binary_size: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An available release. Inspect it to get the digest required to switch to it."
)]
pub struct ProviderUpdate {
    pub version: String,
    pub discovered_at: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The release that was active before the current one. Trakkin keeps a copy, so switching back to it works while the registry is offline."
)]
pub struct PreviousProviderRelease {
    pub version: String,
    pub index_digest: String,
    /// Whether this version of Trakkin can still run the release.
    pub compatible: bool,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The provider release currently active on this instance.")]
pub struct Provider {
    pub publisher: Option<String>,
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    pub source_id: Uuid,
    pub name: Option<String>,
    /// Path to the provider's icon.
    #[schema(required = true)]
    pub icon: Option<String>,
    pub description: Option<String>,
    pub version: String,
    pub platform: String,
    /// The OCI index selected at installation.
    pub index_digest: String,
    /// SHA-256 digest of the executable.
    pub binary_digest: String,
    pub update_policy: ProviderUpdatePolicy,
    pub available_update: Option<ProviderUpdate>,
    pub previous_release: Option<PreviousProviderRelease>,
    /// Why the last automatic update failed, or why the installed release cannot run.
    pub last_update_error: Option<String>,
    pub installed_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One time a release became active on this instance.")]
pub struct ProviderInstallation {
    pub version: String,
    pub index_digest: String,
    /// The verified signer, if the source has a publisher.
    pub publisher: Option<String>,
    /// Whether an automatic update made the switch.
    pub automatic: bool,
    pub installed_at: i64,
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

impl From<providers::AvailableProvider> for AvailableProvider {
    fn from(source: providers::AvailableProvider) -> Self {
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

impl From<providers::ProviderMaintainer> for ProviderMaintainer {
    fn from(source: providers::ProviderMaintainer) -> Self {
        Self {
            name: source.name,
            email: source.email,
            url: source.url,
        }
    }
}

impl From<providers::ProviderSource> for ProviderSource {
    fn from(snapshot: providers::ProviderSource) -> Self {
        Self {
            id: snapshot.id,
            interval_minutes: snapshot.interval_minutes,
            repository_url: snapshot.repository_url,
            publisher: snapshot.publisher.map(Into::into),
            available_providers: snapshot
                .available_providers
                .into_iter()
                .map(Into::into)
                .collect(),
            trusted_at: timestamp(snapshot.trusted_at),
            revoked_at: snapshot.revoked_at.map(timestamp),
            last_checked_at: snapshot.last_checked_at.map(timestamp),
            next_check_at: snapshot.next_check_at.map(timestamp),
            last_error: snapshot.last_error,
        }
    }
}

impl From<providers::ProviderReleaseInspection> for ProviderReleaseInspection {
    fn from(snapshot: providers::ProviderReleaseInspection) -> Self {
        Self {
            provider_id: snapshot.provider_id,
            version: snapshot.version,
            name: snapshot.name,
            icon: snapshot.icon,
            description: snapshot.description,
            repository_url: snapshot.repository_url,
            homepage_url: snapshot.homepage_url,
            documentation_url: snapshot.documentation_url,
            release_notes_url: snapshot.release_notes_url,
            license: snapshot.license,
            maintainer: snapshot.maintainer.map(Into::into),
            distributor: snapshot.distributor,
            published_at: snapshot.published_at.map(timestamp),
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
        }
    }
}

impl Provider {
    pub fn new(snapshot: providers::Provider, public_url: &PublicUrl) -> Self {
        Self {
            icon: snapshot
                .icon
                .then(|| provider_icon(&snapshot.provider_id, public_url)),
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
            available_update: snapshot.available_update.map(|update| ProviderUpdate {
                version: update.version,
                discovered_at: timestamp(update.discovered_at),
            }),
            previous_release: snapshot
                .previous_release
                .map(|release| PreviousProviderRelease {
                    version: release.version,
                    index_digest: release.index_digest,
                    compatible: release.compatible,
                }),
            last_update_error: snapshot.last_update_error,
            installed_at: timestamp(snapshot.installed_at),
            updated_at: timestamp(snapshot.updated_at),
        }
    }
}

impl From<providers::ProviderInstallation> for ProviderInstallation {
    fn from(snapshot: providers::ProviderInstallation) -> Self {
        Self {
            version: snapshot.version,
            index_digest: snapshot.index_digest,
            publisher: snapshot.publisher,
            automatic: snapshot.automatic,
            installed_at: timestamp(snapshot.installed_at),
        }
    }
}

fn default_interval_minutes() -> Option<i32> {
    Some(360)
}
